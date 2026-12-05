import { gpuView, View } from "nsh";
import type { Player, VrmBody } from "livliv-nsh-native";

/** Raw GPU view rendering a `Player` (2.5D LivLiv puppet) on its own render thread. */
export const PuppetGpuView = gpuView<{ handle: number; revision: number }>(
  "livliv-nsh-native/puppet",
  { props: ["handle", "revision"] },
);

/** Raw GPU view rendering a `VrmBody` (3D VRM avatar) on its own render thread. */
export const VrmGpuView = gpuView<{ handle: number; revision: number }>(
  "livliv-nsh-native/vrm",
  { props: ["handle", "revision"] },
);

export interface LivLivViewProps {
  /** The Rust-backed `Player` instance to display. */
  player: Player;
  /** Increment when a new model or framing option is loaded so paused views redraw. */
  revision?: number;
  /** Enable cheek touch/drag interaction on soft parts (`rig.parts`). Default: `true`. */
  interactive?: boolean;
  /** Optional Tailwind class list on the host container. */
  class?: string;
}

/**
 * Interactive 2.5D LivLiv character surface with per-view layout-aware model-space touch hit-testing
 * and cumulative drag displacement forwarding to `rig.parts`.
 */
export function LivLivView(props: LivLivViewProps) {
  let downAt: [number, number] | null = null;
  let viewWidth = 0;
  let viewHeight = 0;

  const toModel = (e: { locationX: number; locationY: number }): [number, number] | null => {
    const pt =
      viewWidth >= 1 && viewHeight >= 1
        ? props.player.canvasToModelIn(e.locationX, e.locationY, viewWidth, viewHeight)
        : props.player.canvasToModel(e.locationX, e.locationY);
    return pt.length >= 2 ? [pt[0], pt[1]] : null;
  };

  return (
    <View
      class={props.class ?? "flex-1"}
      onLayout={(e) => {
        viewWidth = e.bounds.size.width;
        viewHeight = e.bounds.size.height;
      }}
      onTouchStart={(e) => {
        if (props.interactive !== false) {
          const pt = toModel(e);
          if (pt && props.player.touchDown(pt[0], pt[1])) {
            downAt = pt;
            return;
          }
        }
        downAt = null;
      }}
      onTouchMove={(e) => {
        if (downAt) {
          const pt = toModel(e);
          if (pt) {
            props.player.touchMove(pt[0] - downAt[0], pt[1] - downAt[1]);
          }
        }
      }}
      onTouchEnd={() => {
        if (downAt) {
          props.player.touchUp();
          downAt = null;
        }
      }}
      onTouchCancel={() => {
        if (downAt) {
          props.player.touchCancel();
          downAt = null;
        }
      }}
    >
      <PuppetGpuView
        handle={props.player.id}
        revision={props.revision ?? 0}
        style={{ flex: 1 }}
      />
    </View>
  );
}

export interface VrmAvatarViewProps {
  /** The Rust-backed `VrmBody` instance to display. */
  body: VrmBody;
  /** Increment when a new VRM file is loaded so paused views redraw. */
  revision?: number;
  /** Enable drag-to-orbit camera rotation on the 3D canvas. Default: `true`. */
  interactive?: boolean;
  /** Optional callback providing current `{ yaw, pitch, zoom, yOffset }` so dragging stays in sync with sliders. */
  orbitState?: () => { yaw: number; pitch: number; zoom: number; yOffset?: number };
  /** Called during drag-to-orbit with updated `yaw` and `pitch` (degrees). */
  onOrbitChange?: (yaw: number, pitch: number) => void;
  /** Optional Tailwind class list on the host container. */
  class?: string;
}

/** 3D VRM avatar surface backed by `livliv-nsh-native/vrm` with interactive drag-to-orbit camera. */
export function VrmAvatarView(props: VrmAvatarViewProps) {
  let dragStart: { x: number; y: number; yaw: number; pitch: number; zoom: number; yOffset: number } | null = null;
  let lastYaw = 0;
  let lastPitch = 0;

  return (
    <View
      class={props.class ?? "flex-1"}
      onTouchStart={(e) => {
        if (props.interactive === false) return;
        const cur = props.orbitState?.() ?? { yaw: lastYaw, pitch: lastPitch, zoom: 1, yOffset: 0 };
        dragStart = {
          x: e.locationX,
          y: e.locationY,
          yaw: cur.yaw,
          pitch: cur.pitch,
          zoom: cur.zoom,
          yOffset: cur.yOffset ?? 0,
        };
      }}
      onTouchMove={(e) => {
        if (!dragStart) return;
        const dx = e.locationX - dragStart.x;
        const dy = e.locationY - dragStart.y;
        let yaw = (dragStart.yaw - dx * 0.5) % 360;
        if (yaw > 180) yaw -= 360;
        if (yaw < -180) yaw += 360;
        const pitch = Math.max(-60, Math.min(60, dragStart.pitch + dy * 0.35));
        lastYaw = yaw;
        lastPitch = pitch;
        props.body.setCamera(yaw, pitch, dragStart.zoom, dragStart.yOffset);
        props.onOrbitChange?.(yaw, pitch);
      }}
      onTouchEnd={() => {
        dragStart = null;
      }}
      onTouchCancel={() => {
        dragStart = null;
      }}
    >
      <VrmGpuView
        handle={props.body.id}
        revision={props.revision ?? 0}
        style={{ flex: 1 }}
      />
    </View>
  );
}
