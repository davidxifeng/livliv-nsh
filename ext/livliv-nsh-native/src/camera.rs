//! Camera face tracking (`AVFoundation` + Apple Vision).
//!
//! On macOS with the `camera` Cargo feature enabled, `AVCaptureSession` feeds
//! each camera frame to Apple Vision's `VNDetectFaceLandmarksRequest` and
//! publishes the latest [`Frame`] for [`crate::track::Tracker`]. On other
//! targets or without the `camera` feature, [`Camera::start`] returns a clean
//! feature-unavailable error while keeping the clock helper portable.

use std::sync::LazyLock;
#[cfg(not(all(target_os = "macos", feature = "camera")))]
use std::time::Instant;

#[cfg(not(all(target_os = "macos", feature = "camera")))]
use crate::track::Frame;

#[cfg(not(all(target_os = "macos", feature = "camera")))]
static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);

#[cfg(all(target_os = "macos", feature = "camera"))]
static HOST_EPOCH_S: LazyLock<f64> = LazyLock::new(macos::host_time_s);

/// Monotonic wall-clock time in milliseconds (for tracker timestamps).
#[cfg(all(target_os = "macos", feature = "camera"))]
pub(crate) fn now_ms() -> f64 {
    ((macos::host_time_s() - *HOST_EPOCH_S) * 1000.0).max(0.0)
}

/// Monotonic wall-clock time in milliseconds (for tracker timestamps).
#[cfg(not(all(target_os = "macos", feature = "camera")))]
pub(crate) fn now_ms() -> f64 {
    EPOCH.elapsed().as_secs_f64() * 1000.0
}

#[cfg(all(target_os = "macos", feature = "camera"))]
mod macos {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Condvar, LazyLock, Mutex, mpsc};
    use std::time::Duration;

    use block2::RcBlock;
    use dispatch2::{DispatchQueue, DispatchRetained};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject};
    use objc2::{AnyThread, DefinedClass, define_class, msg_send};
    use objc2_av_foundation::{
        AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput,
        AVCaptureDevicePosition, AVCaptureDeviceTypeBuiltInWideAngleCamera, AVCaptureOutput,
        AVCaptureSession, AVCaptureSessionPreset640x480, AVCaptureVideoDataOutput,
        AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaTypeVideo,
    };
    use objc2_core_media::{CMClock, CMSampleBuffer};
    use objc2_core_video::CVImageBuffer;
    use objc2_foundation::{NSArray, NSDictionary, NSObject, NSObjectProtocol, NSPoint, NSRect};

    use super::{HOST_EPOCH_S, now_ms};
    use crate::track::Frame;

    // Landmark-to-blendshape calibration constants (Vision normalized face-box space).
    const EYE_EAR_OPEN: f64 = 0.16;
    const EYE_EAR_SHUT: f64 = 0.02;
    const EYE_BLINK_BASE: f64 = 0.05;
    const EYE_BLINK_SPAN: f64 = 0.55;
    const BROW_REST_OFFSET: f64 = 0.12;
    const BROW_GAIN: f64 = 6.0;
    const JAW_REST_OFFSET: f64 = 0.02;
    const JAW_GAIN: f64 = 6.0;
    const SMILE_REST_WIDTH: f64 = 0.32;
    const SMILE_GAIN: f64 = 5.0;
    const GAZE_MAX_DEG: f64 = 20.0;
    const GAZE_SCALE: f64 = 0.5;
    const FACE_TRANSLATION_SCALE: f64 = 100.0;

    /// Skip running Vision on incoming frames when no consumer has polled `frame()` for this long.
    const IDLE_SKIP_MS: u64 = 500;

    /// Maximum tolerated delta between a sample buffer's PTS and the host clock before falling back to `now_ms()`.
    const MAX_PTS_SKEW_MS: f64 = 1000.0;

    pub(super) fn host_time_s() -> f64 {
        unsafe { CMClock::host_time_clock().time().seconds() }
    }

    fn now_ms_u64() -> u64 {
        now_ms() as u64
    }

    /// Converts a sample buffer's presentation timestamp into `now_ms()`'s clock domain.
    fn sample_timestamp_ms(sample: &CMSampleBuffer) -> f64 {
        let fallback = now_ms();
        let pts_s = unsafe { sample.presentation_time_stamp().seconds() };
        if !pts_s.is_finite() {
            return fallback;
        }
        let pts_ms = (pts_s - *HOST_EPOCH_S) * 1000.0;
        if pts_ms >= 0.0 && (fallback - pts_ms).abs() <= MAX_PTS_SKEW_MS {
            pts_ms
        } else {
            fallback
        }
    }

    #[derive(Clone, Copy)]
    enum LandmarkRegion {
        AllPoints,
        OuterLips,
        InnerLips,
        LeftEye,
        RightEye,
        LeftEyebrow,
        RightEyebrow,
    }

    #[derive(Clone, Copy)]
    enum FaceAngle {
        Roll,
        Yaw,
        Pitch,
    }

    /// Cached Vision request and ObjC class handles reused across frames on the serial capture queue.
    struct VisionPipeline {
        handler_cls: &'static AnyClass,
        request: Retained<AnyObject>,
        requests: Retained<NSArray<AnyObject>>,
        options: Retained<NSDictionary<NSObject, NSObject>>,
    }

    // SAFETY: `VisionPipeline` is exclusively accessed while holding `Ivars::vision`'s `Mutex`
    // (and only on the serial capture queue); it is never shared concurrently across threads.
    unsafe impl Send for VisionPipeline {}

    impl VisionPipeline {
        fn new() -> Option<Self> {
            let handler_cls = AnyClass::get(c"VNImageRequestHandler")?;
            let request_cls = AnyClass::get(c"VNDetectFaceLandmarksRequest")?;
            let request = unsafe { alloc_init::<AnyObject>(request_cls) }?;
            let requests = NSArray::from_retained_slice(std::slice::from_ref(&request));
            let options = NSDictionary::<NSObject, NSObject>::new();
            Some(Self {
                handler_cls,
                request,
                requests,
                options,
            })
        }

        fn frame_of_buffer(&self, buffer: &CVImageBuffer, timestamp_ms: f64) -> Option<Frame> {
            // Single-phase alloc + initWithCVPixelBuffer:orientation:options: (orientation 1 = Up).
            let handler: Retained<AnyObject> = unsafe {
                let raw: *mut AnyObject = msg_send![self.handler_cls, alloc];
                if raw.is_null() {
                    return None;
                }
                let init: *mut AnyObject = msg_send![
                    raw,
                    initWithCVPixelBuffer: buffer,
                    orientation: 1u32,
                    options: &*self.options as *const _ as *mut AnyObject
                ];
                Retained::from_raw(init)?
            };

            let mut error: *mut AnyObject = std::ptr::null_mut();
            let ok: Bool = unsafe {
                msg_send![&*handler, performRequests: &*self.requests, error: &mut error]
            };
            if !ok.as_bool() || !error.is_null() {
                return None;
            }

            let results: Option<Retained<AnyObject>> =
                unsafe { msg_send![&*self.request, results] };
            let results = results?;
            let count: usize = unsafe { msg_send![&*results, count] };
            if count == 0 {
                return None;
            }

            let obs: Option<Retained<AnyObject>> =
                unsafe { msg_send![&*results, objectAtIndex: 0usize] };
            let obs = obs?;
            let landmarks: Option<Retained<AnyObject>> = unsafe { msg_send![&*obs, landmarks] };
            let landmarks = landmarks?;

            let all = points(&landmarks, LandmarkRegion::AllPoints)?;
            if all.is_empty() {
                return None;
            }
            let outer_lips = points(&landmarks, LandmarkRegion::OuterLips)?;
            let inner_lips = points(&landmarks, LandmarkRegion::InnerLips).unwrap_or_default();
            let left_eye = points(&landmarks, LandmarkRegion::LeftEye)?;
            let right_eye = points(&landmarks, LandmarkRegion::RightEye)?;
            let left_brow = points(&landmarks, LandmarkRegion::LeftEyebrow)?;
            let right_brow = points(&landmarks, LandmarkRegion::RightEyebrow)?;
            if outer_lips.is_empty()
                || left_eye.is_empty()
                || right_eye.is_empty()
                || left_brow.is_empty()
                || right_brow.is_empty()
            {
                return None;
            }

            let roll = number(&obs, FaceAngle::Roll).unwrap_or(0.0);
            let yaw = number(&obs, FaceAngle::Yaw).unwrap_or(0.0);
            let pitch = number(&obs, FaceAngle::Pitch).unwrap_or(0.0);
            let (sr, cr) = roll.sin_cos();
            let (sy, cy) = yaw.sin_cos();
            let (sp, cp) = pitch.sin_cos();
            let r = [
                cr * cy,
                sr * cy,
                -sy,
                cr * sy * sp - sr * cp,
                sr * sy * sp + cr * cp,
                cy * sp,
                cr * sy * cp + sr * sp,
                sr * sy * cp - cr * sp,
                cy * cp,
            ];
            let face_box: NSRect = unsafe { msg_send![&*obs, boundingBox] };
            let cx_img = face_box.origin.x + face_box.size.width * 0.5;
            let cy_img = face_box.origin.y + face_box.size.height * 0.5;
            let (_x0, y0, _x1, y1) = bbox(&all);
            let mut m = [0.0f64; 16];
            m[0] = r[0];
            m[1] = r[3];
            m[2] = r[6];
            m[4] = r[1];
            m[5] = r[4];
            m[6] = r[7];
            m[8] = r[2];
            m[9] = r[5];
            m[10] = r[8];
            m[12] = (0.5 - cx_img) * FACE_TRANSLATION_SCALE;
            m[13] = (cy_img - 0.5) * FACE_TRANSLATION_SCALE;
            m[14] = 0.0;
            m[15] = 1.0;

            let face_h = (y1 - y0).max(1e-3);
            let (fx, fy) = all
                .iter()
                .fold((0.0, f64::MIN), |a, p| if p.1 > a.1 { *p } else { a });
            let (cx, chin) = all
                .iter()
                .fold((0.0, f64::MAX), |a, p| if p.1 < a.1 { *p } else { a });
            let gap_lips = if inner_lips.is_empty() {
                &outer_lips
            } else {
                &inner_lips
            };
            let (_, lip0) = gap_lips
                .iter()
                .fold((0.0, f64::MAX), |a, p| if p.1 < a.1 { *p } else { a });
            let (_, lip1) = gap_lips
                .iter()
                .fold((0.0, f64::MIN), |a, p| if p.1 > a.1 { *p } else { a });
            let mouth_w = outer_lips.iter().fold(0.0f64, |a, p| a.max(p.0))
                - outer_lips.iter().fold(1.0f64, |a, p| a.min(p.0));

            let ear = |eye: &[(f64, f64)]| -> f64 {
                let h = eye.iter().fold(0.0f64, |a, p| a.max(p.0))
                    - eye.iter().fold(1.0f64, |a, p| a.min(p.0));
                let v = eye.iter().fold(0.0f64, |a, p| a.max(p.1))
                    - eye.iter().fold(1.0f64, |a, p| a.min(p.1));
                v / h.max(1e-3)
            };
            let blink = |eye: &[(f64, f64)]| -> f64 {
                (EYE_BLINK_BASE
                    + (EYE_EAR_OPEN - ear(eye)) / (EYE_EAR_OPEN - EYE_EAR_SHUT) * EYE_BLINK_SPAN)
                    .clamp(0.0, 1.0)
            };
            let brow = |brow: &[(f64, f64)], eye: &[(f64, f64)]| -> f64 {
                // Vision normalized coordinates have y increasing upward (brows have larger y than eyes).
                let by = brow.iter().fold(f64::MIN, |a, p| a.max(p.1));
                let ey = eye.iter().map(|p| p.1).sum::<f64>() / eye.len() as f64;
                ((by - ey) / face_h - BROW_REST_OFFSET) * BROW_GAIN
            };

            let mut b = vec![0.0f64; crate::track::BS.len()];
            let put = |b: &mut Vec<f64>, name: &str, v: f64| {
                if let Some(i) = crate::track::BS.iter().position(|n| *n == name) {
                    b[i] = v;
                }
            };
            put(&mut b, "eyeBlinkLeft", blink(&left_eye));
            put(&mut b, "eyeBlinkRight", blink(&right_eye));
            put(
                &mut b,
                "jawOpen",
                (((lip1 - lip0) / face_h - JAW_REST_OFFSET) * JAW_GAIN).clamp(0.0, 1.0),
            );
            let smile = ((mouth_w / face_h - SMILE_REST_WIDTH) * SMILE_GAIN).clamp(0.0, 1.0);
            put(&mut b, "mouthSmileLeft", smile);
            put(&mut b, "mouthSmileRight", smile);
            let brow_l = brow(&left_brow, &left_eye).clamp(-1.0, 1.0);
            let brow_r = brow(&right_brow, &right_eye).clamp(-1.0, 1.0);
            put(&mut b, "browInnerUp", (brow_l + brow_r).max(0.0));
            put(&mut b, "browOuterUpLeft", brow_l.max(0.0));
            put(&mut b, "browOuterUpRight", brow_r.max(0.0));
            put(&mut b, "browDownLeft", (-brow_l).max(0.0));
            put(&mut b, "browDownRight", (-brow_r).max(0.0));

            let gx = (yaw.to_degrees() / GAZE_MAX_DEG).clamp(-1.0, 1.0) * GAZE_SCALE;
            let gy = (-pitch.to_degrees() / GAZE_MAX_DEG).clamp(-1.0, 1.0) * GAZE_SCALE;
            put(&mut b, "eyeLookInLeft", gx.max(0.0));
            put(&mut b, "eyeLookOutRight", gx.max(0.0));
            put(&mut b, "eyeLookOutLeft", (-gx).max(0.0));
            put(&mut b, "eyeLookInRight", (-gx).max(0.0));
            put(&mut b, "eyeLookUpLeft", gy.max(0.0));
            put(&mut b, "eyeLookUpRight", gy.max(0.0));
            put(&mut b, "eyeLookDownLeft", (-gy).max(0.0));
            put(&mut b, "eyeLookDownRight", (-gy).max(0.0));

            let l = vec![fx, fy, cx, lip0, cx, chin, 0.0, 0.0];
            Some(Frame {
                t: timestamp_ms,
                m: Some(m.to_vec()),
                b: Some(b),
                l: Some(l),
            })
        }
    }

    struct Ivars {
        latest: Arc<Mutex<Option<Frame>>>,
        detached: Arc<AtomicBool>,
        last_polled_ms: Arc<AtomicU64>,
        vision: Mutex<Option<VisionPipeline>>,
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and all ivars are Send + Sync.
        #[unsafe(super = NSObject)]
        #[ivars = Ivars]
        struct CaptureDelegate;

        // SAFETY: NSObjectProtocol has no safety requirements.
        unsafe impl NSObjectProtocol for CaptureDelegate {}

        // SAFETY: the method signature matches AVCaptureVideoDataOutputSampleBufferDelegate.
        unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for CaptureDelegate {
            #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
            #[allow(non_snake_case)]
            unsafe fn captureOutput_didOutputSampleBuffer_fromConnection(
                &self,
                _output: &AVCaptureOutput,
                sample_buffer: &CMSampleBuffer,
                _connection: &AVCaptureConnection,
            ) {
                let ivars = self.ivars();
                if ivars.detached.load(Ordering::Acquire) {
                    return;
                }
                if now_ms_u64().saturating_sub(ivars.last_polled_ms.load(Ordering::Relaxed))
                    > IDLE_SKIP_MS
                {
                    return;
                }
                autoreleasepool(|_| {
                    let Some(buffer) = (unsafe { sample_buffer.image_buffer() }) else {
                        return;
                    };
                    let timestamp_ms = sample_timestamp_ms(sample_buffer);
                    let frame = {
                        let mut vision = ivars.vision.lock().unwrap_or_else(|e| e.into_inner());
                        if vision.is_none() {
                            *vision = VisionPipeline::new();
                        }
                        vision
                            .as_ref()
                            .and_then(|pipeline| pipeline.frame_of_buffer(&buffer, timestamp_ms))
                    };
                    if let Some(frame) = frame
                        && !ivars.detached.load(Ordering::Acquire)
                    {
                        *ivars.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame);
                    }
                });
            }
        }
    );

    impl CaptureDelegate {
        fn new(
            latest: Arc<Mutex<Option<Frame>>>,
            detached: Arc<AtomicBool>,
            last_polled_ms: Arc<AtomicU64>,
        ) -> Retained<Self> {
            let this = Self::alloc().set_ivars(Ivars {
                latest,
                detached,
                last_polled_ms,
                vision: Mutex::new(None),
            });
            unsafe { msg_send![super(this), init] }
        }
    }

    struct Native {
        session: Retained<AVCaptureSession>,
        output: Retained<AVCaptureVideoDataOutput>,
        _delegate: Retained<CaptureDelegate>,
        _queue: DispatchRetained<DispatchQueue>,
    }

    // SAFETY: `Native` is moved exclusively between threads (held inside `Camera::native`'s `Mutex`,
    // then moved to the teardown reaper thread); its ObjC handles are never accessed concurrently.
    unsafe impl Send for Native {}

    impl Native {
        fn stop(self) {
            unsafe {
                self.output.setSampleBufferDelegate_queue(None, None);
                self.session.stopRunning();
            }
        }
    }

    /// Coordinates async camera teardown on `Drop` with subsequent `Camera::start()` calls.
    static PENDING_STOPS: LazyLock<(Mutex<usize>, Condvar)> =
        LazyLock::new(|| (Mutex::new(0), Condvar::new()));

    static CAMERA_REAPER: LazyLock<mpsc::Sender<Native>> = LazyLock::new(|| {
        let (tx, rx) = mpsc::channel::<Native>();
        let _ = std::thread::Builder::new()
            .name("livliv-camera-reaper".into())
            .spawn(move || {
                for native in rx {
                    native.stop();
                    let (lock, cvar) = &*PENDING_STOPS;
                    let mut count = lock.lock().unwrap_or_else(|e| e.into_inner());
                    *count = count.saturating_sub(1);
                    cvar.notify_all();
                }
            });
        tx
    });

    fn wait_for_pending_stops() {
        let (lock, cvar) = &*PENDING_STOPS;
        let mut count = lock.lock().unwrap_or_else(|e| e.into_inner());
        while *count > 0 {
            count = cvar.wait(count).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn retire_native_async(native: Native) {
        let (lock, cvar) = &*PENDING_STOPS;
        {
            let mut count = lock.lock().unwrap_or_else(|e| e.into_inner());
            *count += 1;
        }
        if let Err(mpsc::SendError(native)) = CAMERA_REAPER.send(native) {
            native.stop();
            let mut count = lock.lock().unwrap_or_else(|e| e.into_inner());
            *count = count.saturating_sub(1);
            cvar.notify_all();
        }
    }

    /// A running camera and the latest face frame it produced.
    pub struct Camera {
        native: Mutex<Option<Native>>,
        latest: Arc<Mutex<Option<Frame>>>,
        detached: Arc<AtomicBool>,
        last_polled_ms: Arc<AtomicU64>,
    }

    impl Camera {
        /// Requests camera access when undetermined and starts the front camera capture session.
        pub fn start() -> Result<Camera, String> {
            // Ensure any previous session being torn down off-thread finishes stopping first.
            wait_for_pending_stops();

            let media_type =
                unsafe { AVMediaTypeVideo }.ok_or("AVMediaTypeVideo is unavailable")?;
            let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) };
            match status {
                AVAuthorizationStatus::Authorized => {}
                AVAuthorizationStatus::NotDetermined => {
                    let (tx, rx) = mpsc::channel::<bool>();
                    let tx = Mutex::new(Some(tx));
                    let block = RcBlock::new(move |granted: Bool| {
                        if let Some(tx) = tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
                            let _ = tx.send(granted.as_bool());
                        }
                    });
                    unsafe {
                        AVCaptureDevice::requestAccessForMediaType_completionHandler(
                            media_type,
                            &block,
                        );
                    }
                    let granted = rx
                        .recv_timeout(Duration::from_secs(60))
                        .map_err(|_| "camera permission prompt timed out".to_string())?;
                    if !granted {
                        return Err("the camera permission was denied by the user".into());
                    }
                }
                other => {
                    return Err(format!(
                        "the camera is not allowed ({other:?}): allow it in System Settings > Privacy & Security > Camera"
                    ));
                }
            }

            let device = unsafe {
                AVCaptureDevice::defaultDeviceWithDeviceType_mediaType_position(
                    AVCaptureDeviceTypeBuiltInWideAngleCamera,
                    Some(media_type),
                    AVCaptureDevicePosition::Front,
                )
            }
            .or_else(|| unsafe {
                AVCaptureDevice::defaultDeviceWithDeviceType_mediaType_position(
                    AVCaptureDeviceTypeBuiltInWideAngleCamera,
                    Some(media_type),
                    AVCaptureDevicePosition::Unspecified,
                )
            })
            .or_else(|| unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media_type) })
            .ok_or("there is no camera on this Mac")?;

            let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }
                .map_err(|e| {
                    format!("the camera cannot be opened: {}", e.localizedDescription())
                })?;
            let session = unsafe { AVCaptureSession::new() };
            unsafe {
                if session.canSetSessionPreset(AVCaptureSessionPreset640x480) {
                    session.setSessionPreset(AVCaptureSessionPreset640x480);
                }
            }
            if !unsafe { session.canAddInput(&input) } {
                return Err("the camera cannot be added to the capture".into());
            }
            unsafe { session.addInput(&input) };

            let output = unsafe { AVCaptureVideoDataOutput::new() };
            unsafe {
                output.setAlwaysDiscardsLateVideoFrames(true);
                output.setVideoSettings(None);
            }

            let latest = Arc::new(Mutex::new(None));
            let detached = Arc::new(AtomicBool::new(false));
            let last_polled_ms = Arc::new(AtomicU64::new(now_ms_u64()));
            let delegate =
                CaptureDelegate::new(latest.clone(), detached.clone(), last_polled_ms.clone());

            let queue = DispatchQueue::new("livliv.camera", None);
            unsafe {
                output.setSampleBufferDelegate_queue(
                    Some(ProtocolObject::from_ref(&*delegate)),
                    Some(&queue),
                );
            }
            if !unsafe { session.canAddOutput(&output) } {
                return Err("the camera's output cannot be added to the capture".into());
            }
            unsafe { session.addOutput(&output) };
            unsafe { session.startRunning() };

            Ok(Camera {
                native: Mutex::new(Some(Native {
                    session,
                    output,
                    _delegate: delegate,
                    _queue: queue,
                })),
                latest,
                detached,
                last_polled_ms,
            })
        }

        /// Takes the newest captured face frame if one has arrived since the last poll.
        pub fn frame(&self) -> Option<Frame> {
            self.last_polled_ms.store(now_ms_u64(), Ordering::Relaxed);
            self.latest
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
        }

        /// Stops the capture session synchronously and detaches the frame slot.
        #[allow(dead_code)]
        pub fn stop(&mut self) {
            self.detached.store(true, Ordering::Release);
            *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if let Some(native) = self.native.lock().unwrap_or_else(|e| e.into_inner()).take() {
                native.stop();
            }
        }
    }

    impl Drop for Camera {
        fn drop(&mut self) {
            self.detached.store(true, Ordering::Release);
            *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = None;
            // Offload synchronous `AVCaptureSession::stopRunning()` off the JS / render thread.
            if let Some(native) = self.native.lock().unwrap_or_else(|e| e.into_inner()).take() {
                retire_native_async(native);
            }
        }
    }

    /// `[[class alloc] init]`, returning `None` if initialization fails.
    unsafe fn alloc_init<T: objc2::Message>(class: &AnyClass) -> Option<Retained<T>> {
        let raw: *mut AnyObject = unsafe { msg_send![class, alloc] };
        if raw.is_null() {
            return None;
        }
        let init: *mut AnyObject = unsafe { msg_send![raw, init] };
        unsafe { Retained::from_raw(init.cast()) }
    }

    /// Reads `normalizedPoints` (`const CGPoint *`) from a `VNFaceLandmarkRegion2D`.
    fn points(landmarks: &AnyObject, region: LandmarkRegion) -> Option<Vec<(f64, f64)>> {
        let region: Option<Retained<AnyObject>> = unsafe {
            match region {
                LandmarkRegion::AllPoints => msg_send![landmarks, allPoints],
                LandmarkRegion::OuterLips => msg_send![landmarks, outerLips],
                LandmarkRegion::InnerLips => msg_send![landmarks, innerLips],
                LandmarkRegion::LeftEye => msg_send![landmarks, leftEye],
                LandmarkRegion::RightEye => msg_send![landmarks, rightEye],
                LandmarkRegion::LeftEyebrow => msg_send![landmarks, leftEyebrow],
                LandmarkRegion::RightEyebrow => msg_send![landmarks, rightEyebrow],
            }
        };
        let region = region?;
        let count: usize = unsafe { msg_send![&*region, pointCount] };
        if count == 0 {
            return Some(Vec::new());
        }
        let ptr: *const NSPoint = unsafe { msg_send![&*region, normalizedPoints] };
        if ptr.is_null() {
            return None;
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, count) };
        Some(slice.iter().map(|p| (p.x, p.y)).collect())
    }

    /// Reads an optional `NSNumber *` property (`roll`, `yaw`, `pitch`).
    fn number(obj: &AnyObject, angle: FaceAngle) -> Option<f64> {
        let n: Option<Retained<AnyObject>> = unsafe {
            match angle {
                FaceAngle::Roll => msg_send![obj, roll],
                FaceAngle::Yaw => msg_send![obj, yaw],
                FaceAngle::Pitch => msg_send![obj, pitch],
            }
        };
        let n = n?;
        Some(unsafe { msg_send![&*n, doubleValue] })
    }

    fn bbox(points: &[(f64, f64)]) -> (f64, f64, f64, f64) {
        let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y) in points {
            b.0 = b.0.min(*x);
            b.1 = b.1.min(*y);
            b.2 = b.2.max(*x);
            b.3 = b.3.max(*y);
        }
        b
    }

    #[cfg(test)]
    mod tests {
        use std::time::Instant;

        use super::*;

        #[test]
        fn vision_pipeline_links_and_runs_on_cv_pixel_buffer_without_crashing() {
            use objc2_core_video::{CVPixelBufferCreate, kCVPixelFormatType_32BGRA};
            use std::ptr::{NonNull, null_mut};

            // Verify AVFoundation and Vision.framework symbols are linked before running the pipeline.
            assert!(
                unsafe { AVMediaTypeVideo }.is_some(),
                "AVMediaTypeVideo should be available on macOS"
            );
            assert!(
                AnyClass::get(c"VNImageRequestHandler").is_some(),
                "Vision.framework must be linked (VNImageRequestHandler)"
            );
            assert!(
                AnyClass::get(c"VNDetectFaceLandmarksRequest").is_some(),
                "Vision.framework must be linked (VNDetectFaceLandmarksRequest)"
            );

            // Exercise CaptureDelegate ivar initialization (set_ivars + super(init)).
            let _delegate = CaptureDelegate::new(
                Arc::new(Mutex::new(None)),
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicU64::new(now_ms_u64())),
            );

            let mut raw: *mut CVImageBuffer = null_mut();
            let status = unsafe {
                CVPixelBufferCreate(
                    None,
                    64,
                    64,
                    kCVPixelFormatType_32BGRA,
                    None,
                    NonNull::from(&mut raw),
                )
            };
            assert_eq!(status, 0, "CVPixelBufferCreate failed: {status}");
            assert!(!raw.is_null());
            autoreleasepool(|_| {
                let pipeline = VisionPipeline::new().expect("VisionPipeline initializes cleanly");
                let buf_ref: &CVImageBuffer = unsafe { &*raw };
                // Blank buffer has no face, so Vision returns None cleanly across repeated calls.
                assert!(pipeline.frame_of_buffer(buf_ref, now_ms()).is_none());
                assert!(pipeline.frame_of_buffer(buf_ref, now_ms()).is_none());
            });
            unsafe extern "C" {
                fn CFRelease(cf: *const std::ffi::c_void);
            }
            unsafe { CFRelease(raw.cast()) };
        }

        #[test]
        #[ignore = "requires live macOS camera hardware and permission"]
        fn live_camera_starts_and_stops_cleanly() {
            let media_type = unsafe { AVMediaTypeVideo }.expect("AVMediaTypeVideo");
            let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) };
            eprintln!("camera authorization status: {status:?}");
            if status != AVAuthorizationStatus::Authorized {
                eprintln!("skipping live start because authorization status is {status:?}");
                return;
            }
            let mut cam = Camera::start().expect("Camera::start() should succeed when authorized");
            std::thread::sleep(Duration::from_millis(600));
            let frame = cam.frame();
            eprintln!("captured frame: {}", frame.is_some());
            let t0 = Instant::now();
            cam.stop();
            assert!(
                t0.elapsed() < Duration::from_secs(5),
                "Camera::stop() should not hang"
            );
        }
    }
}

#[cfg(all(target_os = "macos", feature = "camera"))]
pub use macos::Camera;

#[cfg(not(all(target_os = "macos", feature = "camera")))]
pub struct Camera;

#[cfg(not(all(target_os = "macos", feature = "camera")))]
impl Camera {
    pub fn start() -> Result<Camera, String> {
        Err("camera tracking requires macOS with the `camera` feature enabled".into())
    }

    pub fn frame(&self) -> Option<Frame> {
        None
    }
}
