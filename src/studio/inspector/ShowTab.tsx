import { Text, View } from "nsh";
import {
  runPerformance,
  selectStageEffect,
  stopShow,
  toggleAutoTour,
} from "../../avatar/controls";
import {
  currentVoiceClip,
  DEFAULT_SPEAKER_NAME,
  director,
  tourRunning,
} from "../../avatar/state";
import {
  effectLabel,
  KUJIRA_SCRIPTS,
  QUICK_REACTIONS,
  STAGE_EFFECT_OPTIONS,
} from "../../kujiraPerformances";
import { Badge, Button, Separator, SliderRow } from "../../ui/Controls";

export function ShowTab() {
  return (
    <View class="gap-3.5">
      <View class="gap-2">
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-xs font-semibold text-foreground">
            Kujira 动作与语音编排 ({KUJIRA_SCRIPTS.length})
          </Text>
          <View class="flex-row items-center gap-1.5">
            <Button
              testID="show-tour"
              label={tourRunning() ? "停止连播" : "连续展演"}
              icon={tourRunning() ? "square" : "play"}
              variant={tourRunning() ? "active" : "primary"}
              size="xs"
              onPress={toggleAutoTour}
            />
            <Button
              testID="show-stop"
              label="停止"
              size="xs"
              variant="ghost"
              disabled={!director.playing() && director.effect() === "none"}
              onPress={() => stopShow(false)}
            />
          </View>
        </View>
        <Text class="text-[11px] text-muted-foreground">
          结合 kikyo 中文情绪语音（Libra-TTS）、口型同步、表情动作、台词气泡与 GPU 粒子特效。
        </Text>

        <View class="gap-2">
          <Each of={KUJIRA_SCRIPTS} key={(s) => s.id}>
            {(script) => {
              const running = () => director.activeScriptId() === script().id;
              return (
                <View
                  class={`rounded-(--radius) border p-2.5 gap-1.5 ${
                    running() ? "border-primary/50 bg-accent/55" : "border-border bg-card"
                  }`}
                >
                  <View class="flex-row items-center justify-between gap-2">
                    <View class="flex-1 gap-0.5">
                      <View class="flex-row items-center gap-1.5">
                        <Text class="text-xs font-semibold text-foreground">
                          {script().title}
                        </Text>
                        <Badge label={script().mood} tone="accent" />
                      </View>
                      <Text class="text-[11px] text-muted-foreground">
                        {script().subtitle}
                      </Text>
                    </View>
                    <View class="flex-row items-center gap-1">
                      <Button
                        testID={`script-${script().id}`}
                        label={running() ? "停止" : "播放"}
                        icon={running() ? "square" : "play"}
                        variant={running() ? "active" : "secondary"}
                        size="xs"
                        onPress={() => {
                          if (running()) stopShow(true);
                          else {
                            tourRunning.set(false);
                            void runPerformance(script(), true);
                          }
                        }}
                      />
                      <Button
                        testID={`script-silent-${script().id}`}
                        label="静音"
                        size="xs"
                        variant="ghost"
                        onPress={() => {
                          tourRunning.set(false);
                          void runPerformance(script(), false);
                        }}
                      />
                    </View>
                  </View>
                  <Text class="text-[11px] text-foreground/85 leading-4">
                    「{script().line}」
                  </Text>
                </View>
              );
            }}
          </Each>
        </View>
      </View>

      <Separator />

      {/* Ambient GPU Particle Effects */}
      <View class="gap-2">
        <View class="flex-row items-center justify-between">
          <Text class="text-xs font-semibold text-foreground">
            舞台粒子特效 (WGSL GPU)
          </Text>
          <Badge label={effectLabel(director.effect())} tone="neutral" />
        </View>
        <View class="flex-row flex-wrap gap-1.5">
          <Each of={STAGE_EFFECT_OPTIONS} key={(opt) => opt.id}>
            {(opt) => (
              <Button
                testID={`effect-${opt().id}`}
                label={opt().label}
                size="sm"
                variant={director.effect() === opt().id ? "active" : "secondary"}
                onPress={() => selectStageEffect(opt().id)}
              />
            )}
          </Each>
        </View>
        <SliderRow
          testID="effect-intensity"
          label="粒子密度与强度"
          value={director.effectIntensity()}
          min={0.3}
          max={1.5}
          step={0.05}
          format={(v) => `${Math.round(v * 100)}%`}
          onChange={(v) => director.effectIntensity.set(v)}
        />
      </View>

      <Separator />

      {/* Nearby Floating Reactions & Kinetic Subtitle */}
      <View class="gap-2">
        <View class="flex-row items-center justify-between">
          <Text class="text-xs font-semibold text-foreground">
            角色周边气泡与台词动画
          </Text>
          <Button
            testID="subtitle-demo"
            label="弹出台词"
            icon="messageSquare"
            size="xs"
            variant="secondary"
            onPress={() => {
              const clip = currentVoiceClip();
              director.showSubtitle(clip.text, {
                speaker: DEFAULT_SPEAKER_NAME,
                mood: clip.mood,
                durationMs: clip.durationMs,
              });
            }}
          />
        </View>
        <View class="flex-row flex-wrap gap-1.5">
          <Each of={QUICK_REACTIONS} key={(r) => r.label}>
            {(r) => (
              <Button
                testID={`react-${r().label}`}
                label={r().label}
                size="xs"
                variant="secondary"
                onPress={() => director.popReaction(r())}
              />
            )}
          </Each>
        </View>
      </View>
    </View>
  );
}
