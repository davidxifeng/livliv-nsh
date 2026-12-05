import { computed, signal } from "nsh";
import {
  type ExpressionItem,
  type FitMode,
  type PartHitRect,
  Player,
  VrmBody,
  type VrmMotionInfo,
} from "livliv-nsh-native";
import { type AvatarDirectorTarget, StageDirector } from "livliv-nsh-native/stage";
import { KUJIRA_VOICES, type KujiraVoiceClip } from "../kujiraPerformances";

export type StageMode = "livliv" | "vrm";
export type InspectorTab = "show" | "expressions" | "voice" | "rig";
export type VrmFitMode = "bust" | "full" | "face";
export type VrmRootMode = "follow" | "in-place" | "raw";

export interface VrmQueueItem {
  uid: number;
  id: string;
  label: string;
  repeat: number; // 1, 2, or 0 (loop/hold)
}

export const PET_WIDTH = 340;
export const PET_HEIGHT = 460;
export const DEFAULT_SPEAKER_NAME = "Kujira";

// Native Rust instances and stage director shared across Studio & Desktop Pet windows.
export const player = new Player();
export const vrm = new VrmBody();
export const director = new StageDirector({ defaultSpeaker: DEFAULT_SPEAKER_NAME });

// Core studio navigation & render revision signals.
export const stageMode = signal<StageMode>("livliv");
export const inspectorTab = signal<InspectorTab>("show");
export const revision = signal(0);
export const vrmRevision = signal(0);

// Loaded model metadata & status signals.
export const livlivSummary = signal("Loading Kujira (assets/p01.livliv)…");
export const vrmSummary = signal("VRM 3D (loads on demand)");
export const loadError = signal<string | null>(null);
export const livlivExpressions = signal<ExpressionItem[]>([]);
export const vrmExpressions = signal<ExpressionItem[]>([]);
export const livlivPartsCount = signal(0);
export const livlivFullBody = signal(false);

// Active avatar expression, playback, gaze & show state.
export const activeExpr = signal<string>("");
export const exprWeight = signal(1.0);
export const playing = signal(true);
export const idleOn = signal(true);
export const awayOn = signal(false);
export const speakingNow = signal(false);
export const gazePreset = signal("auto");
export const selectedVoiceId = signal<string>(KUJIRA_VOICES[0].id);
export const tourRunning = signal(false);

export const currentVoiceClip = computed<KujiraVoiceClip>(
  () => KUJIRA_VOICES.find((v) => v.id === selectedVoiceId()) ?? KUJIRA_VOICES[0],
);

// Manual mouth override signals.
export const mouth = {
  open: signal(0),
  vowel: signal(0),
  overrideOn: signal(false),
};

// Manual pose override signals.
export const pose = {
  angleX: signal(0),
  angleY: signal(0),
  angleZ: signal(0),
  bodyX: signal(0),
  smile: signal(0),
};

// Physics tuning signals (2.5D LivLiv).
export const tuning = {
  turn: signal(1),
  hair: signal(1),
  blink: signal(1),
  breath: signal(1),
  parts: signal(1),
};

// Camera framing signals (2.5D LivLiv).
export const framing = {
  fit: signal<FitMode>("frame"),
  headPortrait: signal(false),
  zoom: signal(1.0),
};

// VRM 3D motion, choreography queue & orbit camera signals.
export const vrmState = {
  fit: signal<VrmFitMode>("bust"),
  motion: signal<string | null>(null),
  vrmaList: signal<VrmMotionInfo[]>([]),
  queue: signal<VrmQueueItem[]>([]),
  queueLoop: signal(true),
  queueActiveIndex: signal<number | null>(null),
  rootMode: signal<VrmRootMode>("follow"),
  motionSpeed: signal(1.0),
  camYaw: signal(0),
  camPitch: signal(0),
  camZoom: signal(1.0),
};

// Camera tracking signals (2.5D LivLiv).
export const camera = {
  on: signal(false),
  mirror: signal(true),
  seen: signal(false),
  note: signal<string | null>(null),
};

// Desktop pet window & hitbox signals.
export const pet = {
  open: signal(false),
  opacity: signal(0.92),
  clickThrough: signal(false),
  allSpaces: signal(false),
  dragArmed: signal(false),
  viewSize: signal({ width: PET_WIDTH, height: PET_HEIGHT }),
  partRects: signal<PartHitRect[]>([]),
};

// Live telemetry signals.
export const readout = signal("waiting for GPU frame…");
export const touchStatus = signal<string | null>(null);

export function activeTarget(): AvatarDirectorTarget {
  return stageMode() === "livliv" ? player : vrm;
}

export function bumpActiveRevision() {
  if (stageMode() === "livliv") revision.set(revision() + 1);
  else vrmRevision.set(vrmRevision() + 1);
}

export function syncTuningFromPlayer() {
  const t = player.tuning;
  tuning.turn.set(t.turn);
  tuning.hair.set(t.hair);
  tuning.blink.set(t.blink);
  tuning.breath.set(t.breath);
  tuning.parts.set(t.parts ?? 1);
}

export function refreshPetPartRects() {
  if (!pet.open() || stageMode() !== "livliv") {
    pet.partRects.set([]);
    return;
  }
  const { width, height } = pet.viewSize();
  pet.partRects.set(player.partRectsIn(width, height));
}
