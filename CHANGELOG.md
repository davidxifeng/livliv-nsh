# Changelog

All notable changes to `livliv-nsh` and the `livliv-nsh-native` (`nshm`) package are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added
- **`StageDirector.playLine()` & `StageDirectorOptions`**: Single-line speech/lip-sync director API with automatic WAV duration parsing (`wavDurationMs`), 2.5D expression weight snapping (`snap25DWeight`), automatic post-speech expression reset, configurable `defaultSpeaker`, and fine-grained subtitle signals (`subtitleMeta`, `subtitleText`, `subtitleSpeaking`, `subtitleProgressPct`).
- **Instance stats & typed framing**: Added `Player.stats`, `VrmBody.stats`, and strict `FitMode` (`"frame" | "whole" | "knee"`) TypeScript union.
- **Documentation suite**: Added [ARCHITECTURE.md](ARCHITECTURE.md) and [CHANGELOG.md](CHANGELOG.md), overhauled [README.md](README.md), [API.md](API.md), [AGENTS.md](AGENTS.md), and [assets/CREDITS.md](assets/CREDITS.md).
- **Test coverage**: Extracted shared test fixtures (`tests/helpers/minimalVrma.ts`), added unit tests for `keyforms`, 2.5D deform/idle regression, step deduplication, clock-injected voice tests, mode-switch/weight-snapping/headless pet TSX coverage, and `StageDirector` unit tests (`tsx/stage/director.test.ts`).

### Changed
- **Modularized Studio & engine internals**:
  - Split `App.tsx` monolith into `src/avatar/{state,runtime,controls,vrmMotion}.ts`, `src/pet/{petController.ts,PetWindow.tsx}`, `src/studio/{TitleBar,StagePanel,inspector/*}.tsx`, and `src/telemetry.ts`.
  - Split `ext/livliv-nsh-native/tsx/stage.tsx` into `tsx/stage/{director,overlay,particles.wgsl,glyphs}.ts*` while preserving the `livliv-nsh-native/stage` public entrypoint.
  - Split 2.5D `parts.rs` into `parts/{mod,read,field,spring,reaction}.rs` and extracted `ReactionState`.
  - Split 3D `Vrm` into immutable `Arc<VrmAsset>`, per-body `VrmPose`, and per-view `Frame`; split `vrm_anim.rs` by extracting `vrm_vrma.rs`, `vrm_motions.rs`, and `vrm_spring.rs`.
- **Performance optimizations**:
  - Unified 4 ms vsync step deduplication across both `PlayerState::step` and `Body::step_at` for multi-view setups (Studio + Desktop Pet).
  - Shared `Arc<VrmGpu>` and `Arc<UploadedAsset>` across views of a `VrmBody`, with per-view lightweight `ViewModel` and `DrawScratch`.
  - Split 2.5D vertex buffers into static UV + dynamic position (visible layers only), consolidated per-layer `Draw` uniforms into a single dynamic-offset uniform buffer, hoisted per-frame trigonometry, and moved 2.5D GPU pass encoding outside the `loaded` lock.
  - Precomputed VRM spring-bone topological order and collider matrices for single-pass O(N) Verlet simulation.
  - Added per-particle squared-distance culling to `STAGE_PARTICLE_SHADER_WGSL`.
  - Cached Apple Vision `VisionPipeline`, switched to sample buffer PTS, skipped Vision inference when idle/paused, and offloaded `AVCaptureSession::stopRunning()` and `cpal::Stream` drops to background reaper threads.
  - Preserved original WAV sample rate for `cpal` playback resampling (24 kHz resampling used only for mouth DSP analysis).
- **Breaking API cleanup**:
  - Removed unused exports: `Player.packageModelJson`, `Player.setKeyforms`, `Player.setTouchReaction`, `Player.addParams`, `Player.setTrackingSmoothing`, `Player.setTrackingBlink`; `VrmBody.setMove`, `VrmBody.loadVrma`, `VrmBody.loadVrmaFile`, `VrmBody.head`, `VrmBody.anchor`, `VrmBody.clearVrmas`, `VrmBody.setMotionLoop`, `VrmBody.motions`, `VrmBody.motionRootMode`, `VrmBody.addParams`; `LivLivView.onUnhandledTouchStart/Move/End`; `StageDirector.activeScriptTitle`.
  - Consolidated `TouchReactionIn` / `TouchReactionOut` into `TouchReaction`.
  - Removed `src/demoAudio.ts` procedural WAV fallback (superseded by bundled 24 kHz WAV voice clips).
  - Removed remaining 2.5D golden-test scaffolding, unused code, and stale web-player parity claims.

### Fixed
- **2.5D idle gaze/brow easing regression**: Preserved smoothed eye/brow state inside `LivelyIdle` instead of reading reset frame params each tick.
- **Load-time safety validation**: Validated GLB/VRM/VRMA buffer views, accessors, skins, spring nodes, 2.5D chain lengths, and lattice dimensions at load time to prevent render-thread panics on malformed files.
- **Mode-switch & 2.5D expression hygiene**: Stopped active shows/speech and reset expressions when switching between 2.5D and VRM modes; snapped 2.5D expression weights away from the `(0.3, 0.7)` double-eye crossfade zone.
- **Audio stream disconnect & disposal cleanup**: Added error-callback flag + wall-clock deadline backstop so `speaking` never stalls on output device disconnect; ensured `VrmBody::dispose()` / `clear()` stops and drops active voices.
- **Nested-folder `.livliv` ZIP loading**: Used `zip::package_model_json` in `load_files` / `load_zip` so archives wrapped in a top-level folder load cleanly.
- **Endianness & NaN safety**: Fixed little-endian keyform decoding (`from_le_bytes`) and NaN-safe median/sort comparisons (`f32::total_cmp` / `f64::total_cmp`).

---

## [0.2.0] - 2026-12

### Added
- **VRMA & Full-Body Motion System**:
  - Multi-clip `.vrma` (`VRMC_vrm_animation` 1.0) library (`addVrma`, `addVrmaFile`, `removeVrma`, `vrmas`) with clean clip naming and deduplicated `vrma:*` ids.
  - Frame-accurate choreography queue (`playMotionSequence`, `motionState`) with per-step `repeat` (`0` = infinite loop), `duration`, `blend` crossfade, and `speed`.
  - Support for `.vrma` `blink`/`blinkLeft`/`blinkRight`, mouth vowels, facial expressions, `lookAt` gaze tracks, height-scaled `hips` translation, and root-motion framing modes (`"follow"`, `"in-place"`, `"raw"`).
  - Six built-in procedural full-body motions (`idle`, `walk`, `wave`, `dance`, `jump`, `spin`), VRM framing presets (`bust`, `full`, `face`), and 3D orbit camera (`setCamera`, `resetCamera`, interactive drag-to-orbit on `<VrmAvatarView />`).
- **Copyright-free showcase bundle**: Bundled `assets/p01.livliv` (Kujira), `assets/vrm/sendagaya_shino.vrm` (Sendagaya Shino v2.0), CC0 `.vrma` demo clips (`demo_greeting.vrma`, `demo_groove.vrma`), and 6 Chinese 24 kHz WAV voice clips (`assets/voices/kujira_*.wav`) with [assets/CREDITS.md](assets/CREDITS.md).
- **LivLiv Studio & Desktop Pet**:
  - Full showcase app with localized expressions, view framing, GPU WGSL ambient particle effects (`sakura`, `snow`, `maple`, `confetti`, `hearts`, `sparkles`), floating reaction callouts, and typewriter subtitles.
  - Smart click-through floating Desktop Pet window (`pointerEvents: "box-none"`, cheek-only hitboxes via `partRectsIn`, `Cmd`/`Ctrl` global modifier drag unlock via `LivLive.dragModifierDown()`, whole-window opacity).
- **macOS Camera Tracking**: Optional `camera` Cargo feature integrating `AVFoundation` + Apple `Vision` (`VNDetectFaceLandmarksRequest`) with `NSCameraUsageDescription` metadata.

### Changed
- Slimmed repository test fixtures to self-contained VRM 0.x/1.0 synthetic golden tests (`ext/livliv-nsh-native/tests/golden/`).

### Fixed
- Fixed `<VrmAvatarView />` horizontal drag yaw direction.
- Stabilized VRM childless spring bones and fixed VRM 0.x/glTF expression morph bindings.
- Made LivLiv/VRM model hot-swapping thread-safe and guarded empty meshes.
