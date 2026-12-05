import { type Signal, Text, View } from "nsh";
import type { FitMode } from "livliv-nsh-native";
import {
  applyFraming,
  applyManualPose,
  resetAllTuning,
  resetPose,
  setCameraMirror,
  toggleCamera,
  updateTuning,
} from "../../avatar/controls";
import {
  camera,
  framing,
  livlivFullBody,
  pet,
  player,
  pose,
  stageMode,
  tuning,
  vrmState,
} from "../../avatar/state";
import {
  applyVrmCamera,
  applyVrmFit,
  resetVrmCamera,
  VRM_FIT_OPTIONS,
} from "../../avatar/vrmMotion";
import {
  movePetToCorner,
  PET_CORNERS,
  setPetAllSpaces,
  setPetClickThrough,
} from "../../pet/petController";
import {
  Badge,
  Button,
  SegmentedControl,
  type SegmentedOption,
  Separator,
  SliderRow,
  SwitchRow,
} from "../../ui/Controls";

interface NumericSliderSpec {
  id: string;
  testID?: string;
  label: string;
  min: number;
  max: number;
  step: number;
  format: (v: number) => string;
}

const FIT_OPTIONS: readonly SegmentedOption<FitMode>[] = [
  { value: "frame", label: "Frame", testID: "fit-frame" },
  { value: "knee", label: "Knee", testID: "fit-knee" },
  { value: "whole", label: "Whole", testID: "fit-whole" },
];

const POSE_SLIDERS: ReadonlyArray<NumericSliderSpec & { sig: Signal<number> }> = [
  {
    id: "angleX",
    testID: "pose-angle-x",
    label: "Head Turn (angleX)",
    sig: pose.angleX,
    min: -30,
    max: 30,
    step: 1,
    format: (v) => `${Math.round(v)}°`,
  },
  {
    id: "angleY",
    testID: "pose-angle-y",
    label: "Head Nod (angleY)",
    sig: pose.angleY,
    min: -30,
    max: 30,
    step: 1,
    format: (v) => `${Math.round(v)}°`,
  },
  {
    id: "angleZ",
    testID: "pose-angle-z",
    label: "Head Tilt (angleZ)",
    sig: pose.angleZ,
    min: -25,
    max: 25,
    step: 1,
    format: (v) => `${Math.round(v)}°`,
  },
  {
    id: "bodyX",
    testID: "pose-body-x",
    label: "Body Turn (bodyX)",
    sig: pose.bodyX,
    min: -10,
    max: 10,
    step: 0.5,
    format: (v) => `${v.toFixed(1)}°`,
  },
  {
    id: "smile",
    testID: "pose-smile",
    label: "Smile Blend",
    sig: pose.smile,
    min: 0,
    max: 1,
    step: 0.05,
    format: (v) => `${Math.round(v * 100)}%`,
  },
];

const VRM_CAMERA_SLIDERS: ReadonlyArray<
  NumericSliderSpec & {
    read: () => number;
    apply: (v: number) => void;
  }
> = [
  {
    id: "yaw",
    testID: "vrm-cam-yaw",
    label: "Orbit Yaw",
    min: -180,
    max: 180,
    step: 5,
    format: (v) => `${Math.round(v)}°`,
    read: () => vrmState.camYaw(),
    apply: (yaw) => applyVrmCamera(yaw, vrmState.camPitch(), vrmState.camZoom()),
  },
  {
    id: "pitch",
    testID: "vrm-cam-pitch",
    label: "Orbit Pitch",
    min: -45,
    max: 45,
    step: 3,
    format: (v) => `${Math.round(v)}°`,
    read: () => vrmState.camPitch(),
    apply: (pitch) => applyVrmCamera(vrmState.camYaw(), pitch, vrmState.camZoom()),
  },
  {
    id: "zoom",
    testID: "vrm-cam-zoom",
    label: "Camera Zoom",
    min: 0.5,
    max: 2.5,
    step: 0.05,
    format: (v) => `${v.toFixed(2)}×`,
    read: () => vrmState.camZoom(),
    apply: (zoom) => applyVrmCamera(vrmState.camYaw(), vrmState.camPitch(), zoom),
  },
];

const TUNING_SLIDERS: ReadonlyArray<
  NumericSliderSpec & {
    key: "turn" | "hair" | "blink" | "breath" | "parts";
    sig: Signal<number>;
  }
> = [
  {
    id: "turn",
    key: "turn",
    label: "Head Turn Scale",
    sig: tuning.turn,
    min: 0,
    max: 2,
    step: 0.05,
    format: (v) => `${v.toFixed(2)}×`,
  },
  {
    id: "hair",
    key: "hair",
    label: "Hair Physics",
    sig: tuning.hair,
    min: 0,
    max: 2,
    step: 0.05,
    format: (v) => `${v.toFixed(2)}×`,
  },
  {
    id: "blink",
    key: "blink",
    label: "Blink Rate",
    sig: tuning.blink,
    min: 0.2,
    max: 3,
    step: 0.1,
    format: (v) => `${v.toFixed(1)}×`,
  },
  {
    id: "breath",
    key: "breath",
    label: "Breathing Depth",
    sig: tuning.breath,
    min: 0,
    max: 2,
    step: 0.05,
    format: (v) => `${v.toFixed(2)}×`,
  },
  {
    id: "parts",
    key: "parts",
    label: "Soft Parts (Cheeks)",
    sig: tuning.parts,
    min: 0,
    max: 2,
    step: 0.05,
    format: (v) => `${v.toFixed(2)}×`,
  },
];

function PetSettingsSection() {
  return (
    <View class="gap-2">
      <View class="flex-row items-center justify-between">
        <Text class="text-xs font-semibold text-foreground">
          Desktop Pet (桌面宠物窗口)
        </Text>
        <Badge
          label={pet.open() ? "已开启" : "未开启"}
          tone={pet.open() ? "success" : "neutral"}
        />
      </View>
      <Text class="text-[11px] text-muted-foreground">
        默认智能穿透：仅脸颊可捏脸，其余区域直接穿透到下方窗口；按住 Cmd 或 Ctrl 即可拖动移动并记忆位置。
      </Text>
      <SliderRow
        testID="pet-opacity-slider"
        label="桌宠整体透明度"
        value={pet.opacity()}
        min={0.25}
        max={1.0}
        step={0.05}
        format={(v) => `${Math.round(v * 100)}%`}
        onChange={pet.opacity.set}
      />
      <View class="flex-row flex-wrap gap-1.5">
        <Each of={PET_CORNERS} key={(c) => c.id}>
          {(corner) => (
            <Button
              testID={corner().testID}
              label={corner().label}
              size="xs"
              disabled={!pet.open()}
              onPress={() => movePetToCorner(corner().id)}
            />
          )}
        </Each>
      </View>
      <SwitchRow
        testID="pet-click-through"
        label="完全点击穿透（含脸颊）"
        description="开启后连脸颊也不响应点击；按住 Cmd 或 Ctrl 键仍可随时拖动移位。"
        checked={pet.clickThrough()}
        onChange={setPetClickThrough}
      />
      <SwitchRow
        testID="pet-all-spaces"
        label="跨桌面空间置顶"
        description="切换 macOS 虚拟桌面时始终跟随显示。"
        checked={pet.allSpaces()}
        onChange={setPetAllSpaces}
      />
    </View>
  );
}

function PoseSection() {
  return (
    <View class="gap-2">
      <View class="flex-row items-center justify-between">
        <Text class="text-xs font-semibold text-foreground">Manual Pose</Text>
        <Button
          testID="pose-reset"
          label="Reset"
          icon="rotateCcw"
          size="xs"
          variant="ghost"
          onPress={resetPose}
        />
      </View>
      <Text class="text-[11px] text-muted-foreground">
        Disable Idle in Face tab to inspect exact static poses.
      </Text>
      <Each of={POSE_SLIDERS} key={(s) => s.id}>
        {(spec) => (
          <SliderRow
            testID={spec().testID}
            label={spec().label}
            value={spec().sig()}
            min={spec().min}
            max={spec().max}
            step={spec().step}
            format={spec().format}
            onChange={(v) => {
              spec().sig.set(v);
              applyManualPose();
            }}
          />
        )}
      </Each>
    </View>
  );
}

function VrmCameraSection() {
  return (
    <View class="gap-3.5">
      <Separator />
      <View class="gap-2">
        <View class="flex-row items-center justify-between">
          <Text class="text-xs font-semibold text-foreground">3D Camera & Framing</Text>
          <Button
            testID="vrm-camera-reset"
            label="Reset"
            icon="rotateCcw"
            size="xs"
            variant="ghost"
            onPress={resetVrmCamera}
          />
        </View>
        <SegmentedControl
          options={VRM_FIT_OPTIONS}
          value={vrmState.fit()}
          onChange={applyVrmFit}
          accessibilityLabel="VRM framing preset"
        />
        <Each of={VRM_CAMERA_SLIDERS} key={(s) => s.id}>
          {(spec) => (
            <SliderRow
              testID={spec().testID}
              label={spec().label}
              value={spec().read()}
              min={spec().min}
              max={spec().max}
              step={spec().step}
              format={spec().format}
              onChange={(v) => spec().apply(v)}
            />
          )}
        </Each>
      </View>
    </View>
  );
}

function LivLivRigSections() {
  return (
    <View class="gap-3.5">
      <Separator />

      <View class="gap-2">
        <Text class="text-xs font-semibold text-foreground">Camera Framing</Text>
        <If when={livlivFullBody()}>
          <SegmentedControl
            options={FIT_OPTIONS}
            value={framing.fit()}
            onChange={(f) => applyFraming(f, framing.headPortrait(), framing.zoom())}
            accessibilityLabel="Full-body framing"
          />
        </If>
        <SwitchRow
          testID="view-head-portrait"
          label="Portrait Head Focus"
          description="Tightly frames the head ellipse for avatar / chat bubbles."
          checked={framing.headPortrait()}
          onChange={(on) => applyFraming(framing.fit(), on, framing.zoom())}
        />
        <SliderRow
          testID="view-zoom"
          label="View Zoom"
          value={framing.zoom()}
          min={0.6}
          max={2.2}
          step={0.05}
          format={(v) => `${v.toFixed(2)}×`}
          onChange={(z) => applyFraming(framing.fit(), framing.headPortrait(), z)}
        />
      </View>

      <Separator />

      <View class="gap-2">
        <View class="flex-row items-center justify-between">
          <Text class="text-xs font-semibold text-foreground">Physics Tuning</Text>
          <Button
            testID="tuning-reset"
            label="Reset"
            icon="rotateCcw"
            size="xs"
            variant="ghost"
            onPress={resetAllTuning}
          />
        </View>
        <Each of={TUNING_SLIDERS} key={(s) => s.id}>
          {(spec) => (
            <SliderRow
              label={spec().label}
              value={spec().sig()}
              min={spec().min}
              max={spec().max}
              step={spec().step}
              format={spec().format}
              onChange={(v) => {
                spec().sig.set(v);
                updateTuning({ [spec().key]: v });
              }}
            />
          )}
        </Each>
      </View>

      <Separator />

      <View class="gap-2">
        <View class="flex-row items-center justify-between">
          <Text class="text-xs font-semibold text-foreground">
            Face Tracking (macOS Vision)
          </Text>
          <If when={camera.on()}>
            <Badge
              label={camera.seen() ? "Face seen" : "Searching…"}
              tone={camera.seen() ? "success" : "warning"}
            />
          </If>
        </View>
        <View class="flex-row flex-wrap gap-2">
          <Button
            testID="camera"
            label={camera.on() ? "Stop Camera" : "Start Camera"}
            icon={camera.on() ? "cameraOff" : "camera"}
            variant={camera.on() ? "active" : "secondary"}
            size="sm"
            onPress={toggleCamera}
          />
          <Button
            testID="camera-calibrate"
            label="Calibrate Front"
            size="sm"
            disabled={!camera.on()}
            onPress={() => player.calibrateTracking()}
          />
        </View>
        <SwitchRow
          label="Mirror Camera"
          checked={camera.mirror()}
          onChange={setCameraMirror}
        />
        <If when={camera.note() !== null}>
          <Text testID="camera-note" class="text-[11px] text-destructive">
            {camera.note()}
          </Text>
        </If>
      </View>
    </View>
  );
}

export function RigTab() {
  return (
    <View class="gap-3.5">
      <PetSettingsSection />
      <Separator />
      <PoseSection />
      <If when={stageMode() === "vrm"}>
        <VrmCameraSection />
      </If>
      <If when={stageMode() === "livliv"}>
        <LivLivRigSections />
      </If>
    </View>
  );
}
