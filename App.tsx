import { cleanup, keymap, mount, Scroll, View } from "nsh";
import { Window } from "nsh/desktop";
import { toggleExpression } from "./src/avatar/controls";
import { loadDefaultLivLiv } from "./src/avatar/runtime";
import {
  inspectorTab,
  type InspectorTab,
  livlivExpressions,
  stageMode,
  vrmExpressions,
} from "./src/avatar/state";
import { disposePetController } from "./src/pet/petController";
import { StagePanel } from "./src/studio/StagePanel";
import { TitleBar } from "./src/studio/TitleBar";
import { FaceTab } from "./src/studio/inspector/FaceTab";
import { RigTab } from "./src/studio/inspector/RigTab";
import { ShowTab } from "./src/studio/inspector/ShowTab";
import { VoiceTab } from "./src/studio/inspector/VoiceTab";
import { startTelemetry } from "./src/telemetry";
import { SegmentedControl, type SegmentedOption } from "./src/ui/Controls";

const INSPECTOR_TABS: readonly SegmentedOption<InspectorTab>[] = [
  { value: "show", label: "Show", icon: "wand", testID: "tab-show" },
  { value: "expressions", label: "Face", icon: "smile", testID: "tab-expressions" },
  { value: "voice", label: "Voice", icon: "volume2", testID: "tab-voice" },
  { value: "rig", label: "Rig", icon: "sliders", testID: "tab-rig" },
];

const EXPRESSION_HOTKEYS = ["1", "2", "3", "4", "5", "6", "7", "8", "9"] as const;

void loadDefaultLivLiv();

function App() {
  const stopTelemetry = startTelemetry();
  cleanup(() => {
    stopTelemetry();
    disposePetController();
  });

  // Bind number keys 1..9 to the active character's expression hotkeys.
  for (const digit of EXPRESSION_HOTKEYS) {
    keymap.bind(digit, () => {
      const list = stageMode() === "livliv" ? livlivExpressions() : vrmExpressions();
      const match = list.find((item) => item.hotkey === digit);
      if (match) toggleExpression(match.id);
    });
  }

  return (
    <View class="flex-1 bg-background">
      <TitleBar />

      <View class="flex-1 flex-row min-h-0">
        <StagePanel />

        <View class="w-96 border-l border-panel-border bg-panel flex-col">
          <View class="p-3 border-b border-panel-border">
            <SegmentedControl
              options={INSPECTOR_TABS}
              value={inspectorTab()}
              onChange={inspectorTab.set}
              accessibilityLabel="Inspector sections"
            />
          </View>

          <Scroll class="flex-1">
            <View class="p-3.5 gap-4">
              <If when={inspectorTab() === "show"}>
                <ShowTab />
              </If>
              <If when={inspectorTab() === "expressions"}>
                <FaceTab />
              </If>
              <If when={inspectorTab() === "voice"}>
                <VoiceTab />
              </If>
              <If when={inspectorTab() === "rig"}>
                <RigTab />
              </If>
            </View>
          </Scroll>
        </View>
      </View>
    </View>
  );
}

mount(() => (
  <Window
    id="main"
    title="LivLiv Studio"
    defaultSize={{ width: 1180, height: 760 }}
    titleBar={{ style: "hidden", height: 48 }}
    activate={false}
  >
    {App}
  </Window>
));
