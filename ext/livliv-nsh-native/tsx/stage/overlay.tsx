import { colorScheme, Image, Shader, Text, token, View } from "nsh";
import type { ReactionAnchor, ReactionTone, StageDirector } from "./director";
import { glyphSvgUri } from "./glyphs";
import {
  STAGE_EFFECT_MODES,
  STAGE_PARTICLE_SHADER_WGSL,
  type StageEffectKind,
} from "./particles.wgsl";

function anchorClass(anchor: ReactionAnchor | undefined, compact: boolean): string {
  switch (anchor ?? "top-right") {
    case "top-left":
      return compact ? "top-5 left-3" : "top-14 left-6";
    case "mid-left":
      return compact ? "top-20 left-3" : "top-32 left-8";
    case "mid-right":
      return compact ? "top-20 right-3" : "top-32 right-8";
    default:
      return compact ? "top-5 right-3" : "top-14 right-6";
  }
}

function reactionToneClasses(tone: ReactionTone | undefined): {
  pill: string;
  text: string;
  icon: "primary" | "accent-foreground" | "warning" | "success";
} {
  switch (tone ?? "accent") {
    case "rose":
      return {
        pill: "border-primary/40 bg-card/90",
        text: "text-primary",
        icon: "primary",
      };
    case "warm":
      return {
        pill: "border-warning/45 bg-card/90",
        text: "text-warning",
        icon: "warning",
      };
    case "cool":
      return {
        pill: "border-border bg-card/90",
        text: "text-accent-foreground",
        icon: "accent-foreground",
      };
    default:
      return {
        pill: "border-primary/35 bg-accent/90",
        text: "text-accent-foreground",
        icon: "accent-foreground",
      };
  }
}

/**
 * Pure GPU particle overlay (`pointerEvents="none"`) rendering sakura petals, snow,
 * autumn maple leaves, confetti, floating hearts, or starlight sparkles over an avatar.
 */
export function StageEffectsLayer(props: {
  effect: StageEffectKind;
  intensity?: number;
  paused?: boolean;
}) {
  return (
    <If when={props.effect !== "none"}>
      <Shader
        testID="stage-particle-shader"
        source={STAGE_PARTICLE_SHADER_WGSL}
        paused={props.paused}
        uniforms={{
          mode: STAGE_EFFECT_MODES[props.effect],
          intensity: props.intensity ?? 1.0,
          dark: colorScheme() === "dark" ? 1.0 : 0.0,
          _pad: 0.0,
        }}
        style={{ pointerEvents: "none" }}
        class="absolute inset-0"
      />
    </If>
  );
}

/**
 * Composable stage overlay layered directly above `<LivLivView />` or `<VrmAvatarView />`.
 * Renders GPU particles, floating emotion/reaction pills around the character, and an
 * animated typewriter speech bubble without blocking pointer or cheek-pinch interaction.
 */
export function AvatarStageOverlay(props: {
  director: StageDirector;
  paused?: boolean;
  /** Compact framing for small floating Desktop Pet windows. */
  compact?: boolean;
}) {
  const compact = () => Boolean(props.compact);

  return (
    <View style={{ pointerEvents: "none" }} class="absolute inset-0">
      {/* 1. 60fps WGSL GPU particle layer */}
      <StageEffectsLayer
        effect={props.director.effect()}
        intensity={props.director.effectIntensity()}
        paused={props.paused}
      />

      {/* 2. Floating reaction callouts around the avatar */}
      <Each of={props.director.reactions()} key={(r) => r.id}>
        {(item) => {
          const styleTone = () => reactionToneClasses(item().tone);
          const glyph = () => item().glyph ?? "sparkle";
          return (
            <View
              testID={`stage-reaction-${item().id}`}
              class={`absolute flex-row items-center gap-1.5 rounded-full border px-3 py-1 shadow-sm ${anchorClass(item().anchor, compact())} ${styleTone().pill}`}
            >
              <Image
                src={glyphSvgUri(glyph())}
                style={{
                  width: compact() ? 12 : 14,
                  height: compact() ? 12 : 14,
                  tintColor: token(styleTone().icon),
                }}
                accessibilityElementsHidden
              />
              <Text class={`${compact() ? "text-[11px]" : "text-xs"} font-semibold ${styleTone().text}`}>
                {item().label}
              </Text>
            </View>
          );
        }}
      </Each>

      {/* 3. Kinetic typewriter speech bubble anchored near the bottom of the stage */}
      <If when={props.director.subtitleMeta() !== null}>
        <View
          class={`absolute inset-x-0 ${compact() ? "bottom-3 px-3" : "bottom-5 px-6"} items-center`}
        >
          <View
            testID="stage-subtitle-card"
            class={`w-full ${compact() ? "max-w-72 px-3 py-2" : "max-w-lg px-4 py-2.5"} rounded-(--radius-lg) border border-border bg-card/92 shadow-sm gap-1.5`}
          >
            <View class="flex-row items-center justify-between gap-2">
              <View class="flex-row items-center gap-1.5">
                <Image
                  src={glyphSvgUri("quote")}
                  style={{
                    width: 12,
                    height: 12,
                    tintColor: token("primary"),
                  }}
                  accessibilityElementsHidden
                />
                <If when={Boolean(props.director.subtitleMeta()?.speaker)}>
                  <Text class="text-[11px] font-semibold text-primary">
                    {props.director.subtitleMeta()?.speaker ?? ""}
                  </Text>
                </If>
                <If when={Boolean(props.director.subtitleMeta()?.mood)}>
                  <View class="rounded-(--radius-sm) bg-accent px-1.5 py-0.5">
                    <Text class="text-[10px] font-medium text-accent-foreground">
                      {props.director.subtitleMeta()?.mood ?? ""}
                    </Text>
                  </View>
                </If>
              </View>
              <If when={props.director.subtitleSpeaking()}>
                <Text class="text-[10px] font-medium text-muted-foreground">Speaking</Text>
              </If>
            </View>

            <Text
              testID="stage-subtitle-text"
              class={`${compact() ? "text-xs leading-4" : "text-sm leading-5"} font-medium text-foreground`}
            >
              {props.director.subtitleText()}
            </Text>

            {/* Subtle speech timeline progress bar */}
            <View class="h-1 w-full rounded-full bg-muted overflow-hidden">
              <View
                class="h-full rounded-full bg-primary"
                style={{
                  width: `${props.director.subtitleProgressPct()}%`,
                }}
              />
            </View>
          </View>
        </View>
      </If>
    </View>
  );
}
