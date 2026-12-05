import type {
  PerformanceScript,
  ReactionSpec,
  StageEffectKind,
} from "livliv-nsh-native/stage";
import voiceCelebrateUrl from "../assets/voices/kujira_celebrate.wav?url";
import voiceGreetingUrl from "../assets/voices/kujira_greeting.wav?url";
import voiceShyUrl from "../assets/voices/kujira_shy.wav?url";
import voiceSleepyUrl from "../assets/voices/kujira_sleepy.wav?url";
import voiceSnowUrl from "../assets/voices/kujira_snow_wonder.wav?url";
import voiceTsundereUrl from "../assets/voices/kujira_tsundere.wav?url";

export interface KujiraVoiceClip {
  id: string;
  title: string;
  mood: string;
  ttsStyle: string;
  text: string;
  durationMs: number;
  url: string;
  expressionId: string;
}

/**
 * 6 expressive Chinese voice clips synthesized locally with kikyo (`voxcpm2`, Voice Design anchor + Controllable Cloning, 48 kHz mono WAV).
 */
export const KUJIRA_VOICES: readonly KujiraVoiceClip[] = [
  {
    id: "greeting",
    title: "元气打招呼",
    mood: "Cheerful",
    ttsStyle: "元气活泼 · 甜美带笑",
    text: "嗨！终于等到你啦，今天也要和我一起元气满满地出发哦！",
    durationMs: 5280,
    url: voiceGreetingUrl,
    expressionId: "smile",
  },
  {
    id: "celebrate",
    title: "惊喜撒花",
    mood: "Excited",
    ttsStyle: "惊喜雀跃 · 轻快欢呼",
    text: "太棒啦！真的成功了呢！快看看这满屏的惊喜，全都是给你的！",
    durationMs: 5360,
    url: voiceCelebrateUrl,
    expressionId: "laugh",
  },
  {
    id: "shy",
    title: "害羞心动",
    mood: "Tender",
    ttsStyle: "害羞软糯 · 温柔气声",
    text: "唔，别一直盯着我看啦，怪不好意思的，心跳都变快了呢。",
    durationMs: 6220,
    url: voiceShyUrl,
    expressionId: "shy",
  },
  {
    id: "tsundere",
    title: "鼓脸傲娇",
    mood: "Tsundere",
    ttsStyle: "傲娇娇嗔 · 由硬转软",
    text: "哼！才不是在等你呢！不过，既然你都来了，就勉强原谅你吧。",
    durationMs: 6080,
    url: voiceTsundereUrl,
    expressionId: "puffed",
  },
  {
    id: "snow_wonder",
    title: "冬日初雪",
    mood: "Warm",
    ttsStyle: "清甜温暖 · 治愈锚点",
    text: "哇，下雪了！你看窗外亮晶晶的雪花，好想和你一起去接住它呀。",
    durationMs: 8140,
    url: voiceSnowUrl,
    expressionId: "surprised",
  },
  {
    id: "sleepy",
    title: "困倦晚安",
    mood: "Sleepy",
    ttsStyle: "轻声哄睡 · 温暖柔和",
    text: "好像有点困了呢。今晚也辛苦你啦，早点休息，晚安哦。",
    durationMs: 6640,
    url: voiceSleepyUrl,
    expressionId: "x_ad5b9e",
  },
];

const voiceById = new Map<string, KujiraVoiceClip>(KUJIRA_VOICES.map((v) => [v.id, v]));

function voiceBackedScript(
  spec: Omit<PerformanceScript, "line" | "durationMs" | "voiceId"> & { voiceId: string },
): PerformanceScript {
  const voice = voiceById.get(spec.voiceId);
  if (!voice) {
    throw new Error(`Unknown Kujira voiceId in performance script: ${spec.voiceId}`);
  }
  return {
    ...spec,
    line: voice.text,
    durationMs: voice.durationMs,
  };
}

const voiceBytesCache = new Map<string, Uint8Array>();

/** Fetches and caches a bundled Chinese voice clip's WAV bytes via NSH's `asset:/` URL. */
export async function loadKujiraVoiceBytes(voiceId: string): Promise<Uint8Array | null> {
  const cached = voiceBytesCache.get(voiceId);
  if (cached) return cached;
  const clip = voiceById.get(voiceId);
  if (!clip) return null;
  const res = await fetch(clip.url);
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} loading voice clip ${clip.id}`);
  }
  const bytes = new Uint8Array(await res.arrayBuffer());
  voiceBytesCache.set(voiceId, bytes);
  return bytes;
}

/**
 * Pre-choreographed performances pairing Kujira's expressions, actions, gaze, Chinese TTS, and GPU effects.
 *
 * Note: LivLiv 2.5D expressions are full-face painted patches whose opacity ramps through
 * `smooth(0.3, 0.7, weight)`. Always use full strength (`1.0`) or neutral (`null`/`0`) for sustained cues
 * so the patch never parks in `(0.3, 0.7)` where both neutral and expression eyes overlap semi-transparently.
 */
export const KUJIRA_SCRIPTS: readonly PerformanceScript[] = [
  voiceBackedScript({
    id: "sakura-greeting",
    title: "樱吹雪 · 元气开场",
    subtitle: "笑 + 眨眼 + 大笑 · 跳跃与点头",
    mood: "樱吹雪",
    speaker: "Kujira",
    effect: "sakura",
    effectIntensity: 1.05,
    voiceId: "greeting",
    cues: [
      {
        atMs: 0,
        expression: { id: "smile", weight: 1.0 },
        action: { id: "hop", strength: 1.0 },
        gaze: { x: 0, y: 0.08 },
        reaction: { label: "元气满满", glyph: "sparkle", anchor: "top-right", tone: "rose", durationMs: 2200 },
      },
      {
        atMs: 1400,
        expression: { id: "x_e9e777", weight: 1.0 },
        action: { id: "tilt", strength: 0.9 },
        gaze: { x: 0.25, y: 0.05 },
        reaction: { label: "Wink ~", glyph: "music", anchor: "top-left", tone: "accent", durationMs: 2000 },
      },
      {
        atMs: 3600,
        expression: { id: "laugh", weight: 1.0 },
        action: { id: "nod", strength: 1.0 },
        gaze: { x: 0, y: 0.0 },
        reaction: { label: "出发啦！", glyph: "sparkle", anchor: "mid-right", tone: "warm", durationMs: 1680 },
      },
      {
        atMs: 4800,
        expression: { id: "smile", weight: 1.0 },
        blink: true,
      },
    ],
  }),
  voiceBackedScript({
    id: "confetti-celebration",
    title: "满屏撒花 · 惊喜庆祝",
    subtitle: "惊讶 + 大笑 + 得意 · 连跳庆祝",
    mood: "撒花庆祝",
    speaker: "Kujira",
    effect: "confetti",
    effectIntensity: 1.2,
    voiceId: "celebrate",
    cues: [
      {
        atMs: 0,
        expression: { id: "surprised", weight: 1.0 },
        action: { id: "hop", strength: 1.0 },
        gaze: { x: 0, y: 0.15 },
        reaction: { label: "太棒啦！", glyph: "party", anchor: "top-right", tone: "warm", durationMs: 2000 },
      },
      {
        atMs: 1280,
        expression: { id: "laugh", weight: 1.0 },
        action: { id: "hop", strength: 0.85 },
        gaze: { x: -0.25, y: 0.2 },
        reaction: { label: "大成功 ★", glyph: "sparkle", anchor: "top-left", tone: "rose", durationMs: 2200 },
      },
      {
        atMs: 3950,
        expression: { id: "x_0b0b98", weight: 1.0 },
        action: { id: "nod", strength: 0.95 },
        gaze: { x: 0.18, y: 0.0 },
        reaction: { label: "全都是给你的", glyph: "heart", anchor: "mid-right", tone: "accent", durationMs: 1410 },
      },
    ],
  }),
  voiceBackedScript({
    id: "shy-heartbeat",
    title: "心动瞬间 · 害羞低头",
    subtitle: "害羞 + 心动 · 躲避视线与轻晃",
    mood: "害羞心动",
    speaker: "Kujira",
    effect: "hearts",
    effectIntensity: 1.0,
    voiceId: "shy",
    cues: [
      {
        atMs: 0,
        expression: { id: "shy", weight: 1.0 },
        action: { id: "shy", strength: 1.0 },
        gaze: { x: -0.5, y: -0.35 },
        reaction: { label: "/// 害羞", glyph: "heart", anchor: "top-left", tone: "rose", durationMs: 2600 },
      },
      {
        atMs: 2950,
        expression: { id: "x_92dd39", weight: 1.0 },
        action: { id: "tilt", strength: 0.75 },
        gaze: { x: 0.42, y: -0.25 },
      },
      {
        atMs: 4300,
        expression: { id: "x_1d1974", weight: 1.0 },
        gaze: { x: 0, y: 0.05 },
        blink: true,
        reaction: { label: "扑通扑通", glyph: "heart", anchor: "top-right", tone: "rose", durationMs: 1920 },
      },
      {
        atMs: 5700,
        expression: { id: "shy", weight: 1.0 },
        action: { id: "nod", strength: 0.5 },
      },
    ],
  }),
  voiceBackedScript({
    id: "autumn-tsundere",
    title: "秋日枫叶 · 傲娇鼓脸",
    subtitle: "鼓脸 + 生气 + 害羞 + 得意",
    mood: "枫叶傲娇",
    speaker: "Kujira",
    effect: "maple",
    effectIntensity: 1.05,
    voiceId: "tsundere",
    cues: [
      {
        atMs: 0,
        expression: { id: "puffed", weight: 1.0 },
        action: { id: "shake", strength: 1.0 },
        gaze: { x: 0.68, y: 0.08 },
        reaction: { label: "哼！", glyph: "flame", anchor: "top-right", tone: "warm", durationMs: 2000 },
      },
      {
        atMs: 1000,
        expression: { id: "angry", weight: 1.0 },
        action: { id: "tilt", strength: 0.8 },
        gaze: { x: -0.45, y: 0.1 },
      },
      {
        atMs: 2450,
        expression: { id: "shy", weight: 1.0 },
        gaze: { x: 0, y: -0.05 },
        action: { id: "nod", strength: 0.65 },
      },
      {
        atMs: 4550,
        expression: { id: "x_0b0b98", weight: 1.0 },
        blink: true,
        reaction: { label: "勉强原谅你~", glyph: "leaf", anchor: "top-left", tone: "warm", durationMs: 1530 },
      },
    ],
  }),
  voiceBackedScript({
    id: "winter-snowfall",
    title: "漫天初雪 · 仰望雪花",
    subtitle: "惊讶 + 心动 + 微笑 · 仰望视线",
    mood: "冬日初雪",
    speaker: "Kujira",
    effect: "snow",
    effectIntensity: 1.1,
    voiceId: "snow_wonder",
    cues: [
      {
        atMs: 0,
        expression: { id: "surprised", weight: 1.0 },
        action: { id: "tilt", strength: 0.9 },
        gaze: { x: 0.2, y: 0.72 },
        reaction: { label: "下雪啦", glyph: "snowflake", anchor: "top-right", tone: "cool", durationMs: 2800 },
      },
      {
        atMs: 3600,
        expression: { id: "x_1d1974", weight: 1.0 },
        gaze: { x: -0.38, y: 0.52 },
        reaction: { label: "亮晶晶", glyph: "sparkle", anchor: "top-left", tone: "cool", durationMs: 2400 },
      },
      {
        atMs: 5900,
        expression: { id: "smile", weight: 1.0 },
        action: { id: "nod", strength: 0.85 },
        gaze: { x: 0, y: 0.06 },
        reaction: { label: "一起接雪花", glyph: "snowflake", anchor: "mid-right", tone: "accent", durationMs: 2240 },
      },
    ],
  }),
  voiceBackedScript({
    id: "starry-goodnight",
    title: "星尘微光 · 困倦晚安",
    subtitle: "困倦 + 温柔微笑 + 缓缓入睡",
    mood: "星夜晚安",
    speaker: "Kujira",
    effect: "sparkles",
    effectIntensity: 1.0,
    voiceId: "sleepy",
    cues: [
      {
        atMs: 0,
        expression: { id: "x_ad5b9e", weight: 1.0 },
        action: { id: "tilt", strength: 0.65 },
        gaze: { x: 0, y: -0.38 },
        reaction: { label: "有点困了…", glyph: "moon", anchor: "top-left", tone: "cool", durationMs: 2400 },
      },
      {
        atMs: 2200,
        expression: { id: "smile", weight: 1.0 },
        action: { id: "nod", strength: 0.6 },
        gaze: { x: 0, y: -0.1 },
      },
      {
        atMs: 5200,
        // Clear patch expression before dozing so closed eyelids do not overlap an expression patch.
        expression: { id: null, weight: 0 },
        away: true,
        reaction: { label: "晚安 Zzz", glyph: "sparkle", anchor: "top-right", tone: "accent", durationMs: 1440 },
      },
    ],
  }),
];

export interface StageEffectOption {
  id: StageEffectKind;
  label: string;
}

export const STAGE_EFFECT_OPTIONS: readonly StageEffectOption[] = [
  { id: "none", label: "关闭" },
  { id: "sakura", label: "樱吹雪" },
  { id: "confetti", label: "撒花" },
  { id: "snow", label: "落雪" },
  { id: "maple", label: "枫叶" },
  { id: "hearts", label: "心动" },
  { id: "sparkles", label: "星光" },
];

export function effectLabel(kind: StageEffectKind): string {
  return STAGE_EFFECT_OPTIONS.find((e) => e.id === kind)?.label ?? kind;
}

export const QUICK_REACTIONS: readonly Omit<ReactionSpec, "id">[] = [
  { label: "元气满满", glyph: "sparkle", anchor: "top-right", tone: "rose" },
  { label: "太棒啦！", glyph: "party", anchor: "top-left", tone: "warm" },
  { label: "心动瞬间", glyph: "heart", anchor: "mid-right", tone: "rose" },
  { label: "哼！", glyph: "flame", anchor: "top-right", tone: "warm" },
  { label: "下雪啦", glyph: "snowflake", anchor: "top-left", tone: "cool" },
  { label: "晚安 Zzz", glyph: "moon", anchor: "mid-left", tone: "cool" },
];
