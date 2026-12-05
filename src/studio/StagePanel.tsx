import { Text, View } from "nsh";
import { AvatarStageOverlay } from "livliv-nsh-native/stage";
import { LivLivView, VrmAvatarView } from "livliv-nsh-native/views";
import { GAZE_PRESETS, selectGaze, triggerBlink } from "../avatar/controls";
import {
  director,
  gazePreset,
  livlivPartsCount,
  livlivSummary,
  loadError,
  player,
  playing,
  readout,
  revision,
  speakingNow,
  stageMode,
  touchStatus,
  vrm,
  vrmRevision,
  vrmState,
  vrmSummary,
} from "../avatar/state";
import { effectLabel } from "../kujiraPerformances";
import { Badge, Button, Icon } from "../ui/Controls";

export function StagePanel() {
  const headerSummary = () =>
    stageMode() === "livliv" ? livlivSummary() : vrmSummary();

  return (
    <View class="flex-1 min-w-0 p-4 gap-3">
      <View class="flex-1 rounded-(--radius-lg) border border-stage-border bg-stage overflow-hidden">
        {/* Top floating info bar inside stage */}
        <View class="flex-row items-center justify-between px-3.5 pt-3 pb-1">
          <View class="flex-row items-center gap-2">
            <Text testID="loaded" class="text-xs font-semibold text-foreground">
              {headerSummary()}
            </Text>
            <If when={stageMode() === "livliv" && livlivPartsCount() > 0}>
              <Badge label="Pinch cheeks" tone="accent" />
            </If>
            <If when={stageMode() === "vrm"}>
              <Badge label="Drag to orbit" tone="neutral" />
            </If>
            <If when={director.effect() !== "none"}>
              <Badge
                testID="active-effect-badge"
                label={effectLabel(director.effect())}
                tone="accent"
              />
            </If>
          </View>
          <Text testID="readout" class="text-[11px] text-muted-foreground">
            {readout()}
          </Text>
        </View>

        {/* GPU Avatar Surface + Composable Stage Overlay (Particles, Reactions, Subtitles) */}
        <View class="flex-1 min-h-0">
          <If
            when={stageMode() === "livliv"}
            else={
              <VrmAvatarView
                body={vrm}
                revision={vrmRevision()}
                orbitState={() => ({
                  yaw: vrmState.camYaw(),
                  pitch: vrmState.camPitch(),
                  zoom: vrmState.camZoom(),
                  yOffset: 0,
                })}
                onOrbitChange={(yaw, pitch) => {
                  vrmState.camYaw.set(yaw);
                  vrmState.camPitch.set(pitch);
                }}
                class="flex-1"
              />
            }
          >
            <LivLivView player={player} revision={revision()} class="flex-1" />
          </If>
          <AvatarStageOverlay director={director} paused={!playing()} />
        </View>

        {/* Bottom status & quick gaze bar */}
        <View class="flex-row items-center justify-between border-t border-stage-border bg-panel/85 px-3.5 py-2 gap-2">
          <View class="flex-row items-center gap-1.5">
            <Icon name="eye" size="xs" color="muted-foreground" />
            <Text class="text-[11px] font-medium text-muted-foreground">Gaze</Text>
            <Each of={GAZE_PRESETS} key={(g) => g.id}>
              {(g) => (
                <Button
                  testID={`gaze-${g().id}`}
                  label={g().label}
                  size="xs"
                  variant={gazePreset() === g().id ? "active" : "ghost"}
                  onPress={() => selectGaze(g().id, g().x, g().y)}
                />
              )}
            </Each>
          </View>

          <View class="flex-row items-center gap-2">
            <If when={touchStatus() !== null}>
              <Badge testID="touch-status" label={touchStatus() ?? ""} tone="success" />
            </If>
            <If when={speakingNow()}>
              <Badge testID="speaking-badge" label="Speaking" tone="accent" />
            </If>
            <Button
              testID="blink"
              label="Blink"
              size="xs"
              variant="secondary"
              onPress={triggerBlink}
            />
          </View>
        </View>
      </View>

      <If when={loadError() !== null}>
        <Text testID="load-error" class="text-xs text-destructive px-1">
          {loadError()}
        </Text>
      </If>
    </View>
  );
}
