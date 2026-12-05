import { Text, View } from "nsh";
import { openVrmaFile } from "../../avatar/runtime";
import { vrmState } from "../../avatar/state";
import {
  addMotionToQueue,
  clearVrmQueue,
  cycleQueueRepeat,
  moveQueueItem,
  playVrmQueue,
  queueAllLoadedVrmas,
  removeQueueItem,
  removeVrmaClip,
  setVrmMotionSpeed,
  setVrmRootMode,
  stopVrmMotion,
  toggleVrmMotion,
  VRM_MOTIONS,
  VRM_ROOT_OPTIONS,
} from "../../avatar/vrmMotion";
import { Badge, Button, SegmentedControl, Separator, SliderRow } from "../../ui/Controls";

export function VrmMotionPanel() {
  return (
    <View class="gap-2.5">
      <Separator />
      <View class="flex-row items-center justify-between">
        <Text class="text-xs font-semibold text-foreground">
          Full-Body Motions (VRM 骨骼动作)
        </Text>
        <View class="flex-row items-center gap-1">
          <Button
            testID="vrm-load-vrma"
            label="Load .vrma…"
            icon="folderOpen"
            size="xs"
            variant="secondary"
            onPress={() => void openVrmaFile()}
          />
          <Button
            testID="vrm-motion-stop"
            label="Stop"
            size="xs"
            variant="ghost"
            disabled={vrmState.motion() === null}
            onPress={stopVrmMotion}
          />
        </View>
      </View>

      <View class="flex-row flex-wrap gap-1.5">
        <Each of={VRM_MOTIONS} key={(m) => m.id}>
          {(m) => (
            <View class="flex-row items-center gap-0.5">
              <Button
                testID={`vrm-motion-${m().id}`}
                label={m().label}
                size="sm"
                variant={vrmState.motion() === m().id ? "active" : "secondary"}
                onPress={() => toggleVrmMotion(m().id)}
              />
              <Button
                testID={`vrm-queue-add-${m().id}`}
                label=""
                accessibilityLabel={`Add ${m().label} to queue`}
                icon="plus"
                size="xs"
                variant="ghost"
                onPress={() => addMotionToQueue(m().id, m().label)}
              />
            </View>
          )}
        </Each>
      </View>

      <If when={vrmState.vrmaList().length > 0}>
        <View class="gap-1.5 rounded-(--radius) border border-border bg-card p-2">
          <View class="flex-row items-center justify-between">
            <Text class="text-[11px] font-semibold text-foreground">
              Loaded .vrma Clips ({vrmState.vrmaList().length})
            </Text>
            <If when={vrmState.vrmaList().length >= 2}>
              <Button
                testID="vrm-queue-all"
                label="Queue All"
                icon="list"
                size="xs"
                variant="secondary"
                onPress={queueAllLoadedVrmas}
              />
            </If>
          </View>
          <View class="gap-1">
            <Each of={vrmState.vrmaList()} key={(c) => c.id}>
              {(clip) => (
                <View class="flex-row items-center justify-between gap-1">
                  <Button
                    testID={`vrm-clip-${clip().id}`}
                    label={`${clip().name} · ${clip().duration.toFixed(1)}s`}
                    size="xs"
                    variant={vrmState.motion() === clip().id ? "active" : "secondary"}
                    onPress={() => toggleVrmMotion(clip().id)}
                  />
                  <View class="flex-row items-center gap-0.5">
                    <Button
                      testID={`vrm-clip-queue-${clip().id}`}
                      label=""
                      accessibilityLabel={`Add ${clip().name} to queue`}
                      icon="plus"
                      size="xs"
                      variant="ghost"
                      onPress={() => addMotionToQueue(clip().id, clip().name)}
                    />
                    <Button
                      testID={`vrm-clip-remove-${clip().id}`}
                      label=""
                      accessibilityLabel={`Remove ${clip().name}`}
                      icon="x"
                      size="xs"
                      variant="ghost"
                      onPress={() => removeVrmaClip(clip().id)}
                    />
                  </View>
                </View>
              )}
            </Each>
          </View>
        </View>
      </If>

      <View class="gap-1.5 rounded-(--radius) border border-border bg-card p-2">
        <View class="flex-row items-center justify-between">
          <Text class="text-[11px] font-semibold text-foreground">
            Motion Choreography (动作编排 · {vrmState.queue().length})
          </Text>
          <View class="flex-row items-center gap-1">
            <Button
              testID="vrm-queue-loop"
              label={vrmState.queueLoop() ? "Loop" : "Once"}
              icon="repeat"
              size="xs"
              variant={vrmState.queueLoop() ? "active" : "ghost"}
              onPress={() => vrmState.queueLoop.set(!vrmState.queueLoop())}
            />
            <Button
              testID="vrm-queue-play"
              label="Play Queue"
              icon="play"
              size="xs"
              variant="primary"
              disabled={vrmState.queue().length === 0}
              onPress={playVrmQueue}
            />
            <Button
              testID="vrm-queue-clear"
              label="Clear"
              icon="trash"
              size="xs"
              variant="ghost"
              disabled={vrmState.queue().length === 0}
              onPress={clearVrmQueue}
            />
          </View>
        </View>
        <If when={vrmState.queue().length === 0}>
          <Text class="text-[11px] text-muted-foreground">
            点击上方动作旁的 + 加入编排序列，或一次选择多个 .vrma 文件自动连续播放。
          </Text>
        </If>
        <If when={vrmState.queue().length > 0}>
          <View class="gap-1">
            <Each of={vrmState.queue()} key={(q) => q.uid}>
              {(item, idx) => (
                <View class="flex-row items-center justify-between gap-1">
                  <View class="flex-row items-center gap-1.5">
                    <Badge
                      label={String(idx() + 1)}
                      tone={vrmState.queueActiveIndex() === idx() ? "accent" : "neutral"}
                    />
                    <Text class="text-xs text-foreground">{item().label}</Text>
                  </View>
                  <View class="flex-row items-center gap-0.5">
                    <Button
                      testID={`vrm-q-rep-${item().uid}`}
                      label={item().repeat === 0 ? "" : `${item().repeat}×`}
                      accessibilityLabel={
                        item().repeat === 0 ? "Loop motion" : `Repeat ${item().repeat} times`
                      }
                      icon={item().repeat === 0 ? "repeat" : undefined}
                      size="xs"
                      variant="secondary"
                      onPress={() => cycleQueueRepeat(item().uid)}
                    />
                    <Button
                      testID={`vrm-q-up-${item().uid}`}
                      label=""
                      accessibilityLabel="Move up"
                      icon="chevronUp"
                      size="xs"
                      variant="ghost"
                      disabled={idx() === 0}
                      onPress={() => moveQueueItem(item().uid, -1)}
                    />
                    <Button
                      testID={`vrm-q-dn-${item().uid}`}
                      label=""
                      accessibilityLabel="Move down"
                      icon="chevronDown"
                      size="xs"
                      variant="ghost"
                      disabled={idx() === vrmState.queue().length - 1}
                      onPress={() => moveQueueItem(item().uid, 1)}
                    />
                    <Button
                      testID={`vrm-q-del-${item().uid}`}
                      label=""
                      accessibilityLabel="Remove from queue"
                      icon="x"
                      size="xs"
                      variant="ghost"
                      onPress={() => removeQueueItem(item().uid)}
                    />
                  </View>
                </View>
              )}
            </Each>
          </View>
        </If>
      </View>

      <View class="gap-1">
        <Text class="text-[11px] font-medium text-muted-foreground">
          Root Motion (根位移模式)
        </Text>
        <SegmentedControl
          options={VRM_ROOT_OPTIONS}
          value={vrmState.rootMode()}
          onChange={setVrmRootMode}
          accessibilityLabel="VRM root motion mode"
        />
      </View>

      <SliderRow
        testID="vrm-motion-speed"
        label="Motion speed"
        value={vrmState.motionSpeed()}
        min={0.25}
        max={2.0}
        step={0.05}
        format={(v) => `${v.toFixed(2)}×`}
        onChange={setVrmMotionSpeed}
      />
    </View>
  );
}
