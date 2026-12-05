import { displays, Window } from "nsh/desktop";
import { LivLive } from "livliv-nsh-native";
import {
  pet,
  PET_HEIGHT,
  PET_WIDTH,
  refreshPetPartRects,
} from "../avatar/state";
import { renderPetWindow } from "./PetWindow";

export type PetCorner = "bottom-right" | "bottom-left" | "top-right" | "center";

export const PET_CORNERS: ReadonlyArray<{ id: PetCorner; testID: string; label: string }> = [
  { id: "bottom-right", testID: "pet-pos-br", label: "右下角" },
  { id: "bottom-left", testID: "pet-pos-bl", label: "左下角" },
  { id: "top-right", testID: "pet-pos-tr", label: "右上角" },
  { id: "center", testID: "pet-pos-center", label: "居中" },
];

const PET_EDGE_PADDING = 24;
const DRAG_MODIFIER_POLL_MS = 60;
const OPACITY_HIGH_THRESHOLD = 0.88;
const OPACITY_MID_THRESHOLD = 0.6;
const OPACITY_STEP_MID = 0.72;
const OPACITY_STEP_LOW = 0.48;
const OPACITY_STEP_FULL = 1.0;

let dragPollTimer: ReturnType<typeof setInterval> | null = null;

function petPositionFor(corner: PetCorner): { x: number; y: number } | undefined {
  const all = displays();
  const disp = all.find((d) => d.primary) ?? all[0];
  if (!disp) return undefined;
  const { origin, size } = disp.visibleBounds;
  switch (corner) {
    case "bottom-left":
      return {
        x: Math.round(origin.x + PET_EDGE_PADDING),
        y: Math.round(origin.y + size.height - PET_HEIGHT - PET_EDGE_PADDING),
      };
    case "top-right":
      return {
        x: Math.round(origin.x + size.width - PET_WIDTH - PET_EDGE_PADDING),
        y: Math.round(origin.y + PET_EDGE_PADDING),
      };
    case "center":
      return {
        x: Math.round(origin.x + (size.width - PET_WIDTH) / 2),
        y: Math.round(origin.y + (size.height - PET_HEIGHT) / 2),
      };
    default:
      return {
        x: Math.round(origin.x + size.width - PET_WIDTH - PET_EDGE_PADDING),
        y: Math.round(origin.y + size.height - PET_HEIGHT - PET_EDGE_PADDING),
      };
  }
}

export function movePetToCorner(corner: PetCorner) {
  const win = Window.get("pet");
  const pos = petPositionFor(corner);
  if (win && pos) {
    win.setBounds({ origin: pos, animated: true });
  }
}

export function syncPetWindowPointerMode() {
  const win = Window.get("pet");
  if (!win) return;
  // Full click-through ("none") only when explicitly requested and Cmd/Ctrl drag is not armed;
  // otherwise "box-none" lets cheek hitboxes or the drag overlay capture events selectively.
  const mode = pet.clickThrough() && !pet.dragArmed() ? "none" : "box-none";
  win.set({ pointerEvents: mode });
}

function stopDragModifierPoll() {
  if (dragPollTimer !== null) {
    clearInterval(dragPollTimer);
    dragPollTimer = null;
  }
}

function startDragModifierPoll() {
  stopDragModifierPoll();
  dragPollTimer = setInterval(() => {
    const armed = LivLive.dragModifierDown();
    if (armed !== pet.dragArmed()) {
      pet.dragArmed.set(armed);
      syncPetWindowPointerMode();
    }
  }, DRAG_MODIFIER_POLL_MS);
}

function onPetClosed() {
  stopDragModifierPoll();
  pet.dragArmed.set(false);
  pet.partRects.set([]);
  pet.open.set(false);
}

export function setPetClickThrough(on: boolean) {
  pet.clickThrough.set(on);
  syncPetWindowPointerMode();
}

export function setPetAllSpaces(on: boolean) {
  pet.allSpaces.set(on);
  Window.get("pet")?.set({ workspaces: on ? "all" : "current" });
}

export function cyclePetOpacity() {
  const cur = pet.opacity();
  const next =
    cur > OPACITY_HIGH_THRESHOLD
      ? OPACITY_STEP_MID
      : cur > OPACITY_MID_THRESHOLD
        ? OPACITY_STEP_LOW
        : OPACITY_STEP_FULL;
  pet.opacity.set(next);
}

export function togglePetWindow() {
  const existing = Window.get("pet");
  if (existing) {
    existing.close();
    return;
  }
  const win = Window.open(
    () => renderPetWindow({ onClose: togglePetWindow, onCycleOpacity: cyclePetOpacity }),
    {
      id: "pet",
      defaultSize: { width: PET_WIDTH, height: PET_HEIGHT },
      defaultPosition: petPositionFor("bottom-right"),
      restoreBounds: true,
      transparent: true,
      shadow: false,
      frame: "none",
      movable: true,
      focusable: false,
      level: "floating",
      workspaces: pet.allSpaces() ? "all" : "current",
      pointerEvents: pet.clickThrough() ? "none" : "box-none",
      activate: false,
    },
  );
  win.on("close", onPetClosed);
  pet.open.set(true);
  startDragModifierPoll();
  refreshPetPartRects();
}

export function disposePetController() {
  stopDragModifierPoll();
}
