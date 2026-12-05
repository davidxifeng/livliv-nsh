import type { VrmMotionInfo } from "livliv-nsh-native";
import type { SegmentedOption } from "../ui/Controls";
import { ensurePlaying } from "./controls";
import {
  idleOn,
  vrm,
  type VrmFitMode,
  type VrmQueueItem,
  vrmRevision,
  type VrmRootMode,
  vrmState,
} from "./state";

const VRM_QUEUE_DEFAULT_BLEND = 0.25;
const VRM_QUEUE_DEFAULT_SPEED = 1.0;

export const VRM_FIT_OPTIONS: readonly SegmentedOption<VrmFitMode>[] = [
  { value: "bust", label: "Bust", testID: "vrm-fit-bust" },
  { value: "full", label: "Full Body", testID: "vrm-fit-full" },
  { value: "face", label: "Face", testID: "vrm-fit-face" },
];

export const VRM_MOTIONS: ReadonlyArray<{ id: string; label: string; fullBody: boolean }> = [
  { id: "idle", label: "Idle", fullBody: false },
  { id: "walk", label: "Walk 走路", fullBody: true },
  { id: "wave", label: "Wave 招手", fullBody: false },
  { id: "dance", label: "Dance 摇摆", fullBody: true },
  { id: "jump", label: "Jump 跳跃", fullBody: true },
  { id: "spin", label: "Spin 转圈", fullBody: true },
];

export const VRM_ROOT_OPTIONS: readonly SegmentedOption<VrmRootMode>[] = [
  { value: "follow", label: "Follow", testID: "vrm-root-follow" },
  { value: "in-place", label: "In-Place", testID: "vrm-root-inplace" },
  { value: "raw", label: "Raw", testID: "vrm-root-raw" },
];

let nextQueueUid = 1;

export function toQueueItems(
  clips: readonly Pick<VrmMotionInfo, "id" | "name">[],
  repeat = 1,
): VrmQueueItem[] {
  return clips.map((clip) => ({
    uid: nextQueueUid++,
    id: clip.id,
    label: clip.name,
    repeat,
  }));
}

export function applyVrmFit(next: VrmFitMode) {
  vrmState.fit.set(next);
  vrm.setFit(next);
  vrmRevision.set(vrmRevision() + 1);
}

/** Switches VRM framing from bust to full body when a full-body motion starts, else bumps revision. */
export function ensureFullBodyFit() {
  if (vrmState.fit() === "bust") {
    applyVrmFit("full");
  } else {
    vrmRevision.set(vrmRevision() + 1);
  }
}

export function applyVrmCamera(
  yaw = vrmState.camYaw(),
  pitch = vrmState.camPitch(),
  zoom = vrmState.camZoom(),
) {
  vrmState.camYaw.set(yaw);
  vrmState.camPitch.set(pitch);
  vrmState.camZoom.set(zoom);
  vrm.setCamera(yaw, pitch, zoom, 0);
  vrmRevision.set(vrmRevision() + 1);
}

export function resetVrmCamera() {
  vrm.resetCamera();
  vrmState.camYaw.set(0);
  vrmState.camPitch.set(0);
  vrmState.camZoom.set(1.0);
  vrmRevision.set(vrmRevision() + 1);
}

export function refreshVrmVrmaList() {
  vrmState.vrmaList.set(vrm.vrmas);
}

/** Re-applies current UI VRM preferences (idle, framing, speed, root motion) to the native VrmBody. */
export function applyVrmPreferencesToBody() {
  vrm.setIdle(idleOn());
  vrm.setFit(vrmState.fit());
  vrm.setMotionSpeed(vrmState.motionSpeed());
  vrm.setMotionRootMode(vrmState.rootMode());
}

export function stopVrmMotion() {
  vrm.stopMotion();
  vrmState.motion.set(null);
  vrmState.queueActiveIndex.set(null);
  vrmRevision.set(vrmRevision() + 1);
}

export function toggleVrmMotion(id: string) {
  if (vrmState.motion() === id && vrmState.queueActiveIndex() === null) {
    stopVrmMotion();
    return;
  }
  ensurePlaying();
  if (vrm.setMotion(id)) {
    vrmState.motion.set(id);
    vrmState.queueActiveIndex.set(null);
    const meta = VRM_MOTIONS.find((m) => m.id === id);
    if (meta?.fullBody || id.startsWith("vrma:")) {
      ensureFullBodyFit();
    } else {
      vrmRevision.set(vrmRevision() + 1);
    }
  }
}

export function addMotionToQueue(id: string, label: string, repeat = 1) {
  vrmState.queue.set([...vrmState.queue(), { uid: nextQueueUid++, id, label, repeat }]);
}

export function removeQueueItem(uid: number) {
  vrmState.queue.set(vrmState.queue().filter((item) => item.uid !== uid));
}

export function moveQueueItem(uid: number, dir: -1 | 1) {
  const list = [...vrmState.queue()];
  const idx = list.findIndex((item) => item.uid === uid);
  if (idx < 0) return;
  const target = idx + dir;
  if (target < 0 || target >= list.length) return;
  const [item] = list.splice(idx, 1);
  list.splice(target, 0, item);
  vrmState.queue.set(list);
}

export function cycleQueueRepeat(uid: number) {
  vrmState.queue.set(
    vrmState.queue().map((item) => {
      if (item.uid !== uid) return item;
      const next = item.repeat === 1 ? 2 : item.repeat === 2 ? 0 : 1;
      return { ...item, repeat: next };
    }),
  );
}

export function clearVrmQueue() {
  vrmState.queue.set([]);
  if (vrmState.queueActiveIndex() !== null) {
    stopVrmMotion();
  }
}

export function playVrmQueue() {
  const list = vrmState.queue();
  if (list.length === 0) return;
  ensurePlaying();
  const steps = list.map((item) => ({
    id: item.id,
    repeat: item.repeat,
    blend: VRM_QUEUE_DEFAULT_BLEND,
    speed: VRM_QUEUE_DEFAULT_SPEED,
  }));
  if (vrm.playMotionSequence(steps, vrmState.queueLoop())) {
    const state = vrm.motionState;
    vrmState.motion.set(state.active ?? list[0].id);
    vrmState.queueActiveIndex.set(state.sequenceIndex ?? 0);
    ensureFullBodyFit();
  }
}

export function queueAllLoadedVrmas() {
  const clips = vrmState.vrmaList();
  if (clips.length === 0) return;
  vrmState.queue.set(toQueueItems(clips));
  playVrmQueue();
}

export function removeVrmaClip(id: string) {
  vrm.removeVrma(id);
  refreshVrmVrmaList();
  vrmState.queue.set(vrmState.queue().filter((item) => item.id !== id));
  const state = vrm.motionState;
  vrmState.motion.set(state.active ?? null);
  vrmState.queueActiveIndex.set(state.sequenceIndex ?? null);
  vrmRevision.set(vrmRevision() + 1);
}

export function setVrmRootMode(mode: VrmRootMode) {
  vrmState.rootMode.set(mode);
  vrm.setMotionRootMode(mode);
  vrmRevision.set(vrmRevision() + 1);
}

export function setVrmMotionSpeed(speed: number) {
  vrmState.motionSpeed.set(speed);
  vrm.setMotionSpeed(speed);
}
