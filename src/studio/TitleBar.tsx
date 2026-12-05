import { colorScheme, Text, View } from "nsh";
import { titleBar } from "nsh/desktop";
import { toggleAppearance, togglePlay } from "../avatar/controls";
import { openModelFile, switchStageMode } from "../avatar/runtime";
import { pet, playing, stageMode, type StageMode } from "../avatar/state";
import { togglePetWindow } from "../pet/petController";
import { Button, Icon, SegmentedControl, type SegmentedOption } from "../ui/Controls";

const STAGE_OPTIONS: readonly SegmentedOption<StageMode>[] = [
  { value: "livliv", label: "Kujira (2.5D)", icon: "user", testID: "mode-livliv" },
  { value: "vrm", label: "VRM (3D)", icon: "box", testID: "mode-vrm" },
];

export function TitleBar() {
  return (
    <View
      desktop={{ windowDrag: true }}
      class="h-12 flex-row items-center justify-between border-b border-panel-border bg-panel px-4"
      style={{ paddingLeft: Math.max(16, titleBar().left + 10) }}
    >
      <View desktop={{ windowDrag: false }} class="flex-row items-center gap-3">
        <View class="flex-row items-center gap-1.5">
          <Icon name="sparkles" size="sm" color="primary" />
          <Text class="text-sm font-semibold text-foreground">LivLiv Studio</Text>
        </View>
        <SegmentedControl
          options={STAGE_OPTIONS}
          value={stageMode()}
          onChange={switchStageMode}
          accessibilityLabel="Avatar engine mode"
        />
        <Button
          testID="open-file"
          label="Open File…"
          icon="folderOpen"
          size="sm"
          onPress={() => void openModelFile()}
        />
      </View>

      <View desktop={{ windowDrag: false }} class="flex-row items-center gap-2">
        <Button
          testID="pet"
          label={pet.open() ? "Close Pet" : "Desktop Pet"}
          icon="externalLink"
          variant={pet.open() ? "active" : "secondary"}
          size="sm"
          onPress={togglePetWindow}
        />
        <Button
          testID="play"
          label={playing() ? "Pause" : "Play"}
          icon={playing() ? "pause" : "play"}
          size="sm"
          onPress={togglePlay}
        />
        <Button
          testID="theme-toggle"
          label={colorScheme() === "dark" ? "Light" : "Dark"}
          icon={colorScheme() === "dark" ? "sun" : "moon"}
          variant="ghost"
          size="sm"
          onPress={toggleAppearance}
        />
      </View>
    </View>
  );
}
