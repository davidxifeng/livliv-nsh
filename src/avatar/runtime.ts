import { Picker, type PickedFile } from "nsh";
import type {
  BodyExpression,
  ExpressionItem,
  ModelInfo,
  VrmInfo,
  VrmMotionInfo,
} from "livliv-nsh-native";
import kujiraPackageUrl from "../../assets/p01.livliv?url";
import sampleVrmUrl from "../../assets/vrm/sendagaya_shino.vrm?url";
import demoGreetingVrmaUrl from "../../assets/vrma/demo_greeting.vrma?url";
import demoGrooveVrmaUrl from "../../assets/vrma/demo_groove.vrma?url";
import { ensurePlaying, stopShow } from "./controls";
import {
  activeExpr,
  activeTarget,
  awayOn,
  director,
  exprWeight,
  framing,
  gazePreset,
  idleOn,
  livlivExpressions,
  livlivFullBody,
  livlivPartsCount,
  livlivSummary,
  loadError,
  mouth,
  player,
  pose,
  refreshPetPartRects,
  revision,
  speakingNow,
  stageMode,
  type StageMode,
  syncTuningFromPlayer,
  tourRunning,
  vrm,
  vrmExpressions,
  vrmRevision,
  vrmState,
  vrmSummary,
} from "./state";
import {
  applyVrmPreferencesToBody,
  ensureFullBodyFit,
  playVrmQueue,
  refreshVrmVrmaList,
  toQueueItems,
} from "./vrmMotion";

const MAX_PICK_MB = 256;
const MAX_PICK_BYTES = MAX_PICK_MB * 1024 * 1024;
const MAX_EXPRESSION_HOTKEYS = 9;

let livlivLoadSeq = 0;
let vrmLoadSeq = 0;

export async function fetchAssetBytes(url: string): Promise<Uint8Array> {
  const res = await fetch(url);
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} fetching bundled asset ${url}`);
  }
  return new Uint8Array(await res.arrayBuffer());
}

async function readPicked(
  picked: readonly PickedFile[],
  limitMB = MAX_PICK_MB,
): Promise<{ name: string; bytes: Uint8Array }[] | null> {
  const ready: { name: string; bytes: Uint8Array }[] = [];
  for (const item of picked) {
    if (item.status === "tooLarge" || !item.file) {
      loadError.set(`Cannot open ${item.name}: file exceeds the ${limitMB} MB limit.`);
      return null;
    }
    ready.push({ name: item.name, bytes: new Uint8Array(await item.file.arrayBuffer()) });
  }
  return ready;
}

function buildVrmExpressionItems(expressions: readonly BodyExpression[]): ExpressionItem[] {
  return [
    { id: "smile", label: "Smile", hotkey: "1" },
    ...expressions
      .filter((e) => e.id !== "smile")
      .map((e, idx) => ({
        id: e.id,
        label: e.label || e.id,
        labels: e.labels as ExpressionItem["labels"],
        hotkey: idx < MAX_EXPRESSION_HOTKEYS - 1 ? String(idx + 2) : undefined,
      })),
  ];
}

export function resetStageForModelSwap() {
  tourRunning.set(false);
  director.stop({ keepEffect: true, resetExpression: false });
  player.stopSpeaking();
  vrm.stopSpeaking();
  player.clearMouth();
  vrm.clearMouth();
  mouth.overrideOn.set(false);
  mouth.open.set(0);
  mouth.vowel.set(0);
  speakingNow.set(false);
  activeExpr.set("");
  awayOn.set(false);
  gazePreset.set("auto");
  pose.angleX.set(0);
  pose.angleY.set(0);
  pose.angleZ.set(0);
  pose.bodyX.set(0);
  pose.smile.set(0);
}

/**
 * Switches between 2.5D LivLiv and 3D VRM modes cleanly: stops any active show or speech
 * and resets the outgoing target's expression before changing `stageMode` so neither target
 * is left with a stuck open mouth or active expression patch.
 */
export function switchStageMode(next: StageMode) {
  if (next === stageMode()) return;
  const prev = activeTarget();
  stopShow(true);
  prev.stopSpeaking();
  prev.clearMouth();
  prev.setExpression(null, 0);
  mouth.overrideOn.set(false);
  mouth.open.set(0);
  mouth.vowel.set(0);
  if (next === "livliv") {
    exprWeight.set(1.0);
  }
  stageMode.set(next);
  if (next === "vrm") {
    ensureDefaultVrmLoaded();
  }
  refreshPetPartRects();
}

function applyLoadedLivLiv(info: ModelInfo) {
  const parts = player.parts;
  livlivPartsCount.set(parts.length);
  livlivFullBody.set(info.fullBody);
  livlivExpressions.set(info.expressionItems);
  framing.fit.set("frame");
  framing.headPortrait.set(false);
  framing.zoom.set(1.0);
  player.setFit("frame");
  player.setView(0, 0, 1.0, false);
  player.setIdle(idleOn());
  syncTuningFromPlayer();
  const partsText = parts.length > 0 ? ` · ${parts.length} soft parts` : "";
  livlivSummary.set(
    `${info.name} · ${Math.round(info.width)}×${Math.round(info.height)} · ${info.layers} layers${partsText}`,
  );
  revision.set(revision() + 1);
  refreshPetPartRects();
}

function applyLoadedVrm(info: VrmInfo) {
  applyVrmPreferencesToBody();
  vrmExpressions.set(buildVrmExpressionItems(info.expressions));
  vrmSummary.set(`${info.name} · ${info.expressions.length} expressions (VRM)`);
  refreshVrmVrmaList();
  const state = vrm.motionState;
  vrmState.motion.set(state.active ?? null);
  vrmState.queueActiveIndex.set(state.sequenceIndex ?? null);
  vrmRevision.set(vrmRevision() + 1);
  refreshPetPartRects();
}

export async function loadDefaultLivLiv() {
  const seq = ++livlivLoadSeq;
  loadError.set(null);
  try {
    const bytes = await fetchAssetBytes(kujiraPackageUrl);
    if (seq !== livlivLoadSeq) return;
    const info = await player.loadZip(bytes);
    if (seq !== livlivLoadSeq) return;
    applyLoadedLivLiv(info);
  } catch (err) {
    if (seq !== livlivLoadSeq) return;
    const msg = err instanceof Error ? err.message : String(err);
    livlivSummary.set(`Load failed: ${msg}`);
    loadError.set(msg);
  }
}

export async function loadDefaultVrm() {
  const seq = ++vrmLoadSeq;
  vrmSummary.set("Loading Sendagaya Shino (VRM)…");
  try {
    const bytes = await fetchAssetBytes(sampleVrmUrl);
    if (seq !== vrmLoadSeq) return;
    const info = await vrm.loadFiles([{ path: "sendagaya_shino.vrm", bytes }]);
    if (seq !== vrmLoadSeq) return;
    applyLoadedVrm(info);
    if (vrm.vrmas.length === 0) {
      const [greetBytes, grooveBytes] = await Promise.all([
        fetchAssetBytes(demoGreetingVrmaUrl),
        fetchAssetBytes(demoGrooveVrmaUrl),
      ]);
      if (seq !== vrmLoadSeq) return;
      const gInfo = await vrm.addVrma(greetBytes, "demo_greeting.vrma", false);
      const rInfo = await vrm.addVrma(grooveBytes, "demo_groove.vrma", false);
      refreshVrmVrmaList();
      if (vrmState.queue().length === 0) {
        vrmState.queue.set(toQueueItems([gInfo, rInfo]));
      }
      vrmRevision.set(vrmRevision() + 1);
    }
  } catch (err) {
    if (seq !== vrmLoadSeq) return;
    vrmSummary.set(`VRM unavailable: ${err instanceof Error ? err.message : String(err)}`);
  }
}

export function ensureDefaultVrmLoaded() {
  if (vrmLoadSeq === 0) {
    void loadDefaultVrm();
  }
}

export async function loadVrmaFiles(files: { name: string; bytes: Uint8Array }[]) {
  if (files.length === 0) return;
  ensureDefaultVrmLoaded();
  const added: VrmMotionInfo[] = [];
  for (let i = 0; i < files.length; i += 1) {
    const f = files[i];
    const info = await vrm.addVrma(f.bytes, f.name, files.length === 1 && i === 0);
    added.push(info);
  }
  refreshVrmVrmaList();
  ensurePlaying();
  if (stageMode() !== "vrm") {
    switchStageMode("vrm");
  }
  if (files.length === 1 && added[0]) {
    vrmState.motion.set(added[0].id);
    vrmState.queueActiveIndex.set(null);
  } else if (added.length > 1) {
    vrmState.queue.set(toQueueItems(added));
    playVrmQueue();
  }
  ensureFullBodyFit();
  refreshPetPartRects();
}

export async function openVrmaFile() {
  loadError.set(null);
  try {
    const picked = await Picker.pickFiles({
      multiple: true,
      maxSize: MAX_PICK_BYTES,
      filters: [{ name: "VRM Animations (.vrma, .glb)", extensions: ["vrma", "glb"] }],
    });
    const ready = await readPicked(picked, MAX_PICK_MB);
    if (!ready) return;
    await loadVrmaFiles(ready);
  } catch (err) {
    loadError.set(err instanceof Error ? err.message : String(err));
  }
}

export async function openModelFile() {
  loadError.set(null);
  try {
    const picked = await Picker.pickFiles({
      multiple: true,
      maxSize: MAX_PICK_BYTES,
      filters: [
        {
          name: "Character Models & Motions (.livliv, .vrm, .vrma, .glb)",
          extensions: ["livliv", "vrm", "vrma", "glb", "zip"],
        },
      ],
    });
    if (picked.length === 0) return;
    if (picked.every((item) => item.name.toLowerCase().endsWith(".vrma"))) {
      const ready = await readPicked(picked, MAX_PICK_MB);
      if (!ready) return;
      await loadVrmaFiles(ready);
      return;
    }
    const ready = await readPicked([picked[0]], MAX_PICK_MB);
    if (!ready || ready.length === 0) return;
    const { name, bytes } = ready[0];
    const lower = name.toLowerCase();
    if (lower.endsWith(".vrm") || lower.endsWith(".glb")) {
      const seq = ++vrmLoadSeq;
      const info = await vrm.loadFiles([{ path: name, bytes }]);
      if (seq !== vrmLoadSeq) return;
      resetStageForModelSwap();
      stageMode.set("vrm");
      applyLoadedVrm(info);
    } else {
      const seq = ++livlivLoadSeq;
      const info = await player.loadZip(bytes);
      if (seq !== livlivLoadSeq) return;
      resetStageForModelSwap();
      exprWeight.set(1.0);
      stageMode.set("livliv");
      applyLoadedLivLiv(info);
    }
  } catch (err) {
    loadError.set(err instanceof Error ? err.message : String(err));
  }
}
