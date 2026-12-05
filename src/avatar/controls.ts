import { colorScheme, setColorScheme } from "nsh";
import type { FitMode } from "livliv-nsh-native";
import type { PerformanceScript, StageEffectKind } from "livliv-nsh-native/stage";
import {
  KUJIRA_SCRIPTS,
  type KujiraVoiceClip,
  loadKujiraVoiceBytes,
} from "../kujiraPerformances";
import {
  activeExpr,
  activeTarget,
  awayOn,
  bumpActiveRevision,
  camera,
  DEFAULT_SPEAKER_NAME,
  director,
  exprWeight,
  framing,
  gazePreset,
  idleOn,
  loadError,
  mouth,
  player,
  playing,
  pose,
  refreshPetPartRects,
  revision,
  selectedVoiceId,
  speakingNow,
  stageMode,
  syncTuningFromPlayer,
  tourRunning,
  tuning,
  vrm,
} from "./state";

const VOICE_SUBTITLE_HOLD_MS = 900;
const DEFAULT_ACTION_STRENGTH = 1.0;
const MANUAL_VOWEL_OPEN_THRESHOLD = 0.05;
const DEFAULT_MANUAL_VOWEL_OPEN = 0.65;
const TUNING_RESET_KEYS = ["turn", "hair", "blink", "breath", "parts"] as const;

let tourIndex = 0;

export const ACTIONS = [
  { id: "nod", label: "Nod" },
  { id: "shake", label: "Shake" },
  { id: "tilt", label: "Tilt" },
  { id: "hop", label: "Hop" },
  { id: "shy", label: "Shy" },
] as const;

export const GAZE_PRESETS: ReadonlyArray<{
  id: string;
  label: string;
  x: number | null;
  y: number;
}> = [
  { id: "left", label: "Left", x: -0.8, y: 0.0 },
  { id: "up", label: "Up", x: 0.0, y: 0.75 },
  { id: "center", label: "Center", x: 0.0, y: 0.0 },
  { id: "down", label: "Down", x: 0.0, y: -0.75 },
  { id: "right", label: "Right", x: 0.8, y: 0.0 },
  { id: "auto", label: "Auto", x: null, y: 0.0 },
];

export function effectiveExpressionWeight(raw = exprWeight()): number {
  // 2.5D LivLiv expressions are full-face painted patches whose crossfade band is (0.3, 0.7).
  // Snap sustained 2.5D weights to {0, 1} so neutral and expression eyes never ghost together.
  if (stageMode() === "livliv") {
    return raw > 0 ? 1.0 : 0.0;
  }
  return Math.max(0, Math.min(1, raw));
}

export function toggleExpression(id: string) {
  const next = activeExpr() === id ? "" : id;
  const weight = next ? effectiveExpressionWeight() : 0;
  if (activeTarget().setExpression(next || null, weight)) {
    activeExpr.set(next);
    bumpActiveRevision();
  }
}

export function setExpressionWeight(w: number) {
  const nextWeight = effectiveExpressionWeight(w);
  exprWeight.set(nextWeight);
  const current = activeExpr();
  if (current) {
    activeTarget().setExpression(current, nextWeight);
    bumpActiveRevision();
  }
}

export function clearExpression() {
  activeTarget().setExpression(null, 0);
  activeExpr.set("");
  bumpActiveRevision();
}

export function triggerAction(id: string) {
  activeTarget().act(id, DEFAULT_ACTION_STRENGTH);
}

export function togglePlay() {
  const next = !playing();
  if (next) {
    player.play();
    vrm.play();
  } else {
    player.pause();
    vrm.pause();
  }
  playing.set(next);
}

export function ensurePlaying() {
  if (!playing()) togglePlay();
}

export function setIdle(on: boolean) {
  idleOn.set(on);
  player.setIdle(on);
  vrm.setIdle(on);
}

export function setAway(on: boolean) {
  // Clear active 2.5D expression before dozing so an expression patch never overlaps closed eyelids.
  if (on && stageMode() === "livliv" && activeExpr() !== "") {
    player.setExpression(null, 0);
    activeExpr.set("");
    bumpActiveRevision();
  }
  awayOn.set(on);
  player.setAway(on);
  vrm.setAway(on);
}

export function triggerBlink() {
  activeTarget().blink();
}

export function selectGaze(id: string, x: number | null, y: number) {
  gazePreset.set(id);
  player.lookAt(x, y);
  vrm.lookAt(x, y);
}

// Choreography & stage director actions.
export async function runPerformance(script: PerformanceScript, playAudio = true) {
  loadError.set(null);
  mouth.overrideOn.set(false);
  gazePreset.set("auto");
  ensurePlaying();
  if (script.voiceId) selectedVoiceId.set(script.voiceId);
  const target = activeTarget();
  await director.playScript(target, script, {
    playAudio,
    resolveVoice: loadKujiraVoiceBytes,
    onExpressionChange: (id) => {
      activeExpr.set(id);
      bumpActiveRevision();
    },
    onAwayChange: (away) => awayOn.set(away),
    onComplete: () => {
      speakingNow.set(false);
      if (tourRunning()) {
        tourIndex = (tourIndex + 1) % KUJIRA_SCRIPTS.length;
        void runPerformance(KUJIRA_SCRIPTS[tourIndex], playAudio);
      }
    },
  });
  speakingNow.set(Boolean(target.speaking));
}

export function stopShow(keepEffect = false) {
  tourRunning.set(false);
  director.stop({ keepEffect, resetExpression: true });
  player.stopSpeaking();
  vrm.stopSpeaking();
  activeExpr.set("");
  awayOn.set(false);
  speakingNow.set(false);
  gazePreset.set("auto");
  bumpActiveRevision();
}

export function toggleAutoTour() {
  if (tourRunning()) {
    stopShow(false);
    return;
  }
  tourRunning.set(true);
  tourIndex = 0;
  void runPerformance(KUJIRA_SCRIPTS[0], true);
}

export function selectStageEffect(kind: StageEffectKind) {
  director.setEffect(kind);
}

// Voice clip playback via StageDirector.playLine (handles subtitle + expression + post-speech reset).
export async function playVoiceClip(clip: KujiraVoiceClip, playAudio: boolean) {
  tourRunning.set(false);
  selectedVoiceId.set(clip.id);
  mouth.overrideOn.set(false);
  player.clearMouth();
  vrm.clearMouth();
  loadError.set(null);
  ensurePlaying();
  try {
    const bytes = await loadKujiraVoiceBytes(clip.id);
    if (!bytes) {
      loadError.set(`Voice clip not found: ${clip.id}`);
      return;
    }
    const target = activeTarget();
    await director.playLine(
      target,
      {
        text: clip.text,
        wav: bytes,
        speaker: DEFAULT_SPEAKER_NAME,
        mood: clip.mood,
        expressionId: clip.expressionId,
        weight: effectiveExpressionWeight(),
        durationMs: clip.durationMs,
        holdMs: VOICE_SUBTITLE_HOLD_MS,
      },
      {
        playAudio,
        onExpressionChange: (id) => {
          activeExpr.set(id);
          bumpActiveRevision();
        },
        onAwayChange: (away) => awayOn.set(away),
        onComplete: () => {
          speakingNow.set(false);
        },
      },
    );
    speakingNow.set(Boolean(target.speaking));
  } catch (err) {
    loadError.set(err instanceof Error ? err.message : String(err));
  }
}

export function stopVoice() {
  tourRunning.set(false);
  director.stop({ keepEffect: true });
  player.stopSpeaking();
  vrm.stopSpeaking();
  speakingNow.set(false);
}

export function applyManualMouth(open: number, vowel: number) {
  mouth.open.set(open);
  mouth.vowel.set(vowel);
  mouth.overrideOn.set(true);
  if (stageMode() === "livliv") player.setMouth(open, vowel);
  else vrm.setMouth(open, vowel);
  bumpActiveRevision();
}

export function applyManualVowel(vowel: number) {
  const open =
    mouth.open() > MANUAL_VOWEL_OPEN_THRESHOLD ? mouth.open() : DEFAULT_MANUAL_VOWEL_OPEN;
  applyManualMouth(open, vowel);
}

export function releaseManualMouth() {
  mouth.open.set(0);
  mouth.vowel.set(0);
  mouth.overrideOn.set(false);
  player.clearMouth();
  vrm.clearMouth();
  bumpActiveRevision();
}

export function applyManualPose() {
  const values = {
    angleX: pose.angleX(),
    angleY: pose.angleY(),
    angleZ: pose.angleZ(),
    bodyX: pose.bodyX(),
    smile: pose.smile(),
  };
  if (stageMode() === "livliv") player.setParams(values);
  else vrm.setParams(values);
  bumpActiveRevision();
}

export function resetPose() {
  pose.angleX.set(0);
  pose.angleY.set(0);
  pose.angleZ.set(0);
  pose.bodyX.set(0);
  pose.smile.set(0);
  applyManualPose();
}

export function updateTuning(patch: Record<string, number>) {
  try {
    player.setTuning(patch);
  } catch {
    // Ignore before a model is loaded.
  }
}

export function resetAllTuning() {
  for (const key of TUNING_RESET_KEYS) {
    player.resetTuning(key);
  }
  syncTuningFromPlayer();
}

export function applyFraming(nextFit: FitMode, nextHead: boolean, nextZoom: number) {
  framing.fit.set(nextFit);
  framing.headPortrait.set(nextHead);
  framing.zoom.set(nextZoom);
  player.setFit(nextFit);
  player.setView(0, 0, nextZoom, nextHead);
  revision.set(revision() + 1);
  refreshPetPartRects();
}

export function toggleCamera() {
  if (camera.on()) {
    player.stopCamera();
    camera.on.set(false);
    camera.seen.set(false);
    camera.note.set(null);
    return;
  }
  camera.note.set("Requesting camera…");
  player.startCamera().then(
    () => {
      camera.on.set(true);
      camera.note.set(null);
    },
    (err: unknown) => {
      camera.on.set(false);
      camera.note.set(err instanceof Error ? err.message : String(err));
    },
  );
}

export function setCameraMirror(mirror: boolean) {
  camera.mirror.set(mirror);
  player.setTrackingMirror(mirror);
}

export function toggleAppearance() {
  setColorScheme(colorScheme() === "dark" ? "light" : "dark");
}
