import { Text, View } from "nsh";
import {
  ACTIONS,
  clearExpression,
  setAway,
  setExpressionWeight,
  setIdle,
  toggleExpression,
  triggerAction,
} from "../../avatar/controls";
import {
  activeExpr,
  awayOn,
  exprWeight,
  idleOn,
  livlivExpressions,
  stageMode,
  vrmExpressions,
} from "../../avatar/state";
import { Button, Separator, SliderRow, SwitchRow } from "../../ui/Controls";
import { VrmMotionPanel } from "./VrmMotionPanel";

export function FaceTab() {
  const activeExpressions = () =>
    stageMode() === "livliv" ? livlivExpressions() : vrmExpressions();

  return (
    <View class="gap-3">
      <View class="flex-row items-center justify-between">
        <Text class="text-xs font-semibold text-foreground">
          Expressions ({activeExpressions().length})
        </Text>
        <Button
          testID="expr-neutral"
          label="Neutral"
          size="xs"
          variant={activeExpr() === "" ? "active" : "ghost"}
          onPress={clearExpression}
        />
      </View>

      <View class="flex-row flex-wrap gap-1.5">
        <Each of={activeExpressions()} key={(item) => item.id}>
          {(item) => (
            <Button
              testID={`expr-${item().id}`}
              label={item().label}
              badge={item().hotkey ?? undefined}
              size="sm"
              variant={activeExpr() === item().id ? "active" : "secondary"}
              onPress={() => toggleExpression(item().id)}
            />
          )}
        </Each>
      </View>

      {/* Continuous expression intensity applies only to 3D VRM blendshapes; 2.5D LivLiv patches always run at full weight to prevent double-eye ghosting in (0.3, 0.7). */}
      <If when={stageMode() === "vrm"}>
        <SliderRow
          testID="expr-weight"
          label="Expression intensity"
          value={exprWeight()}
          min={0}
          max={1}
          step={0.05}
          format={(v) => `${Math.round(v * 100)}%`}
          onChange={setExpressionWeight}
        />
      </If>

      <Separator />

      <View class="gap-2">
        <Text class="text-xs font-semibold text-foreground">Short Actions</Text>
        <View class="flex-row flex-wrap gap-1.5">
          <Each of={ACTIONS} key={(a) => a.id}>
            {(a) => (
              <Button
                testID={`act-${a().id}`}
                label={a().label}
                size="sm"
                onPress={() => triggerAction(a().id)}
              />
            )}
          </Each>
        </View>
      </View>

      <If when={stageMode() === "vrm"}>
        <VrmMotionPanel />
      </If>

      <Separator />

      <View class="gap-1.5">
        <Text class="text-xs font-semibold text-foreground">State</Text>
        <SwitchRow
          testID="idle-switch"
          label="Automatic Idle Motion"
          description="Breathing, blinking, subtle sway, and spontaneous glances."
          checked={idleOn()}
          onChange={setIdle}
        />
        <SwitchRow
          testID="away"
          label="Doze / Away Pose"
          description="Closes eyes, lowers head gently, and slows breathing."
          checked={awayOn()}
          onChange={setAway}
        />
      </View>
    </View>
  );
}
