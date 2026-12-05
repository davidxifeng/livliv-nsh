import type { FrameStats } from "livliv-nsh-native";
import {
  camera,
  director,
  player,
  readout,
  speakingNow,
  stageMode,
  touchStatus,
  vrm,
  vrmState,
} from "./avatar/state";

const TELEMETRY_INTERVAL_MS = 250;
const TOUCH_REACTION_VISIBLE_THRESHOLD = 0.02;
const TOUCH_POPUP_DURATION_MS = 1700;

let telemetryTimer: ReturnType<typeof setInterval> | null = null;
let wasTouching = false;
let lastReadoutKey = "";
let lastTouchText: string | null = null;

function describeLivLivStats(s: FrameStats): string {
  const views = `${s.views} view${s.views === 1 ? "" : "s"}`;
  if (s.frames === 0) return `ready · ${views}`;
  const fps = s.fps > 0 ? `${Math.round(s.fps)} fps` : `${s.frames} frames`;
  return `${fps} · ${s.renderAvgMs.toFixed(2)} ms · ${s.width}×${s.height} @${s.scale}x · ${views}`;
}

function describeVrmStats(s: FrameStats, isPlaying: boolean): string {
  const live =
    s.frames > 0
      ? ` · ${s.renderAvgMs > 0 ? `${s.renderAvgMs.toFixed(2)} ms · ` : ""}${s.frames} frames · ${s.views} ${s.views === 1 ? "view" : "views"}`
      : "";
  return `VRM 3D · ${isPlaying ? "running" : "paused"}${live}`;
}

function setTouchStatusIfChanged(next: string | null) {
  if (next !== lastTouchText) {
    lastTouchText = next;
    touchStatus.set(next);
  }
}

function pollLivLivTelemetry() {
  const s = player.stats;
  const key = `2d:${s.frames}:${Math.round(s.fps)}:${Math.round(s.renderAvgMs * 100)}:${s.width}x${s.height}@${s.scale}:${s.views}`;
  if (key !== lastReadoutKey) {
    lastReadoutKey = key;
    readout.set(describeLivLivStats(s));
  }

  const touching = player.touching;
  const shown = player.touchReactionShown;
  if (touching && !wasTouching) {
    director.popReaction({
      label: shown.expression ? `捏脸 · ${shown.expression}` : "捏脸~",
      glyph: "heart",
      anchor: "mid-right",
      tone: "rose",
      durationMs: TOUCH_POPUP_DURATION_MS,
    });
  }
  wasTouching = touching;

  if (touching) {
    setTouchStatusIfChanged(
      shown.expression
        ? `Cheek held · ${shown.expression} (${Math.round(shown.weight * 100)}%)`
        : "Cheek held",
    );
  } else if (shown.expression && shown.weight > TOUCH_REACTION_VISIBLE_THRESHOLD) {
    setTouchStatusIfChanged(
      `Touch reaction · ${shown.expression} (${Math.round(shown.weight * 100)}%)`,
    );
  } else {
    setTouchStatusIfChanged(null);
  }

  const isSpeaking = player.speaking;
  if (isSpeaking !== speakingNow()) {
    speakingNow.set(isSpeaking);
  }
  if (camera.on()) {
    const seen = player.trackingSeen;
    if (seen !== camera.seen()) camera.seen.set(seen);
  }
}

function pollVrmTelemetry() {
  const s = vrm.stats;
  const isPlaying = vrm.playing;
  const key = `3d:${isPlaying ? 1 : 0}:${s.frames}:${Math.round(s.renderAvgMs * 100)}:${s.views}`;
  if (key !== lastReadoutKey) {
    lastReadoutKey = key;
    readout.set(describeVrmStats(s, isPlaying));
  }

  setTouchStatusIfChanged(null);
  wasTouching = false;

  const isSpeaking = vrm.speaking;
  if (isSpeaking !== speakingNow()) {
    speakingNow.set(isSpeaking);
  }

  const mstate = vrm.motionState;
  const nextActive = mstate.active ?? null;
  const nextSeqIdx = mstate.sequenceIndex ?? null;
  if (nextActive !== vrmState.motion()) {
    vrmState.motion.set(nextActive);
  }
  if (nextSeqIdx !== vrmState.queueActiveIndex()) {
    vrmState.queueActiveIndex.set(nextSeqIdx);
  }
}

export function stopTelemetry() {
  if (telemetryTimer !== null) {
    clearInterval(telemetryTimer);
    telemetryTimer = null;
  }
}

export function startTelemetry(): () => void {
  stopTelemetry();
  telemetryTimer = setInterval(() => {
    if (stageMode() === "livliv") {
      pollLivLivTelemetry();
    } else {
      pollVrmTelemetry();
    }
  }, TELEMETRY_INTERVAL_MS);
  return stopTelemetry;
}
