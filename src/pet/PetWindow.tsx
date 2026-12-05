import { Text, View } from "nsh";
import { AvatarStageOverlay } from "livliv-nsh-native/stage";
import { PuppetGpuView, VrmGpuView } from "livliv-nsh-native/views";
import {
  director,
  pet,
  player,
  playing,
  refreshPetPartRects,
  revision,
  stageMode,
  vrm,
  vrmRevision,
} from "../avatar/state";
import { Button, Icon } from "../ui/Controls";

export interface PetWindowProps {
  onClose: () => void;
  onCycleOpacity: () => void;
}

export function PetWindow(props: PetWindowProps) {
  let downAt: [number, number] | null = null;

  const toModel = (pageX: number, pageY: number): [number, number] | null => {
    const { width, height } = pet.viewSize();
    const pt = player.canvasToModelIn(pageX, pageY, width, height);
    return pt.length >= 2 ? [pt[0], pt[1]] : null;
  };

  return (
    <View
      testID="pet-root"
      class="flex-1"
      style={{ pointerEvents: "box-none", opacity: pet.opacity() }}
      onLayout={(e) => {
        pet.viewSize.set({ width: e.bounds.size.width, height: e.bounds.size.height });
        refreshPetPartRects();
      }}
    >
      {/* Non-interactive GPU avatar + stage overlay: always click-through */}
      <View style={{ pointerEvents: "none" }} class="flex-1">
        <If
          when={stageMode() === "livliv"}
          else={<VrmGpuView handle={vrm.id} revision={vrmRevision()} style={{ flex: 1 }} />}
        >
          <PuppetGpuView handle={player.id} revision={revision()} style={{ flex: 1 }} />
        </If>
        <AvatarStageOverlay director={director} paused={!playing()} compact />
      </View>

      {/* Default smart click-through mode: ONLY cheek soft-part rects capture touches */}
      <If when={stageMode() === "livliv" && !pet.clickThrough() && !pet.dragArmed()}>
        <Each of={pet.partRects()} key={(r) => r.id}>
          {(rect) => (
            <View
              testID={`pet-part-${rect().id}`}
              style={{
                position: "absolute",
                left: rect().x,
                top: rect().y,
                width: rect().width,
                height: rect().height,
                pointerEvents: "auto",
              }}
              onTouchStart={(e) => {
                const pt = toModel(e.pageX, e.pageY);
                if (pt && player.touchDown(pt[0], pt[1])) {
                  downAt = pt;
                } else {
                  downAt = null;
                }
              }}
              onTouchMove={(e) => {
                if (!downAt) return;
                const pt = toModel(e.pageX, e.pageY);
                if (pt) {
                  player.touchMove(pt[0] - downAt[0], pt[1] - downAt[1]);
                }
              }}
              onTouchEnd={() => {
                if (downAt) {
                  player.touchUp();
                  downAt = null;
                }
              }}
              onTouchCancel={() => {
                if (downAt) {
                  player.touchCancel();
                  downAt = null;
                }
              }}
            />
          )}
        </Each>
      </If>

      {/* Cmd / Ctrl held: full-window native macOS drag layer + quick controls */}
      <If when={pet.dragArmed()}>
        <View
          testID="pet-drag-layer"
          desktop={{ windowDrag: true }}
          style={{ pointerEvents: "auto" }}
          class="absolute inset-0 rounded-(--radius-lg) border border-primary/50 bg-primary/5"
        >
          <View class="absolute top-2 inset-x-0 items-center">
            <View
              desktop={{ windowDrag: true }}
              class="flex-row items-center gap-1.5 rounded-full border border-border bg-card/92 px-2.5 py-1 shadow-sm"
            >
              <Icon name="move" size="xs" color="primary" />
              <Text class="text-[10px] font-semibold text-foreground">Cmd / Ctrl 拖动移动桌宠</Text>
              <View desktop={{ windowDrag: false }} class="flex-row items-center gap-1">
                <Button
                  testID="pet-quick-opacity"
                  label={`${Math.round(pet.opacity() * 100)}%`}
                  size="xs"
                  variant="ghost"
                  onPress={props.onCycleOpacity}
                />
                <Button
                  testID="pet-quick-close"
                  label="关闭"
                  icon="x"
                  size="xs"
                  variant="ghost"
                  onPress={props.onClose}
                />
              </View>
            </View>
          </View>
        </View>
      </If>
    </View>
  );
}

export function renderPetWindow(props: PetWindowProps) {
  return <PetWindow onClose={props.onClose} onCycleOpacity={props.onCycleOpacity} />;
}
