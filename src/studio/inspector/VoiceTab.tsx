import { Text, View } from "nsh";
import {
  applyManualMouth,
  applyManualVowel,
  playVoiceClip,
  releaseManualMouth,
  stopVoice,
} from "../../avatar/controls";
import {
  currentVoiceClip,
  director,
  mouth,
  selectedVoiceId,
  speakingNow,
} from "../../avatar/state";
import { KUJIRA_VOICES } from "../../kujiraPerformances";
import { Badge, Button, Separator, SliderRow } from "../../ui/Controls";

export function VoiceTab() {
  return (
    <View class="gap-3.5">
      <View class="gap-2">
        <View class="flex-row items-center justify-between">
          <Text class="text-xs font-semibold text-foreground">
            kikyo 中文情绪语音库 (VoxCPM2)
          </Text>
          <Badge label="48 kHz WAV" tone="neutral" />
        </View>
        <Text class="text-[11px] text-muted-foreground">
          使用 kikyo 本地合成的 6 段中文情绪语音，自动驱动口型开合、元音形状与台词气泡。
        </Text>

        <View class="flex-row flex-wrap gap-1.5">
          <Each of={KUJIRA_VOICES} key={(v) => v.id}>
            {(clip) => (
              <Button
                testID={`voice-clip-${clip().id}`}
                label={clip().title}
                badge={clip().mood}
                size="sm"
                variant={selectedVoiceId() === clip().id ? "active" : "secondary"}
                onPress={() => selectedVoiceId.set(clip().id)}
              />
            )}
          </Each>
        </View>

        <View class="rounded-(--radius) border border-border bg-card p-2.5 gap-1">
          <View class="flex-row items-center justify-between">
            <Text class="text-xs font-semibold text-foreground">
              {currentVoiceClip().title}
            </Text>
            <Text class="text-[10px] text-muted-foreground">
              {currentVoiceClip().ttsStyle} · {(currentVoiceClip().durationMs / 1000).toFixed(1)}s
            </Text>
          </View>
          <Text class="text-xs text-foreground/90 leading-4">
            「{currentVoiceClip().text}」
          </Text>
        </View>

        <View class="flex-row flex-wrap gap-2">
          <Button
            testID="voice-speak"
            label="播放语音"
            icon="volume2"
            variant="primary"
            size="sm"
            onPress={() => void playVoiceClip(currentVoiceClip(), true)}
          />
          <Button
            testID="voice-lipsync"
            label="仅口型同步"
            icon="sparkles"
            variant="secondary"
            size="sm"
            onPress={() => void playVoiceClip(currentVoiceClip(), false)}
          />
          <Button
            testID="voice-stop"
            label="停止"
            icon="volumeX"
            variant="ghost"
            size="sm"
            disabled={!speakingNow() && !director.playing() && director.subtitleMeta() === null}
            onPress={stopVoice}
          />
        </View>
      </View>

      <Separator />

      <View class="gap-2.5">
        <View class="flex-row items-center justify-between">
          <Text class="text-xs font-semibold text-foreground">
            External Mouth Override
          </Text>
          <Button
            testID="mouth-release"
            label="Release"
            size="xs"
            variant="ghost"
            disabled={!mouth.overrideOn()}
            onPress={releaseManualMouth}
          />
        </View>
        <Text class="text-[11px] text-muted-foreground">
          Directly drives mouth from a host app audio level or TTS viseme stream (`setMouth`).
        </Text>
        <SliderRow
          testID="mouth-open-slider"
          label="Mouth Open"
          value={mouth.open()}
          min={0}
          max={1}
          step={0.02}
          format={(v) => `${Math.round(v * 100)}%`}
          onChange={(v) => applyManualMouth(v, mouth.vowel())}
        />
        <SliderRow
          testID="mouth-vowel-slider"
          label="Vowel (Round o/u ↔ Wide i/e)"
          value={mouth.vowel()}
          min={-1}
          max={1}
          step={0.05}
          format={(v) =>
            v > 0.15
              ? `Wide +${v.toFixed(2)}`
              : v < -0.15
                ? `Round ${v.toFixed(2)}`
                : "Neutral"
          }
          onChange={applyManualVowel}
        />
      </View>
    </View>
  );
}
