import { Text, View } from "nsh";
import {
  Button as BaseButton,
  Slider as BaseSlider,
  Switch as BaseSwitch,
  Tab,
  Tabs,
} from "nsh/base";
import { Icon, type IconColorToken, type IconName } from "./Icon";

export { Icon, type IconColorToken, type IconName };

export type ButtonVariant = "primary" | "secondary" | "ghost" | "active";

const BTN_VARIANT: Record<ButtonVariant, string> = {
  primary: "bg-primary hover:bg-primary-hover active:scale-[0.97]",
  secondary: "border border-border bg-secondary hover:bg-accent active:scale-[0.97]",
  ghost: "hover:bg-secondary active:scale-[0.97]",
  active: "border border-primary/50 bg-accent active:scale-[0.97]",
};

const BTN_TEXT: Record<ButtonVariant, string> = {
  primary: "text-primary-foreground font-semibold",
  secondary: "text-secondary-foreground font-medium",
  ghost: "text-muted-foreground font-medium",
  active: "text-accent-foreground font-semibold",
};

const BTN_ICON_COLOR: Record<ButtonVariant, IconColorToken> = {
  primary: "primary-foreground",
  secondary: "secondary-foreground",
  ghost: "muted-foreground",
  active: "accent-foreground",
};

/** Styled button wrapping `nsh/base` Button with semantic theme tokens and press motion. */
export function Button(props: {
  label: string;
  accessibilityLabel?: string;
  icon?: IconName;
  badge?: string;
  variant?: ButtonVariant;
  size?: "xs" | "sm" | "md";
  disabled?: boolean;
  onPress: () => void;
  testID?: string;
  class?: string;
}) {
  const variant = () => props.variant ?? "secondary";
  const pad = () =>
    props.size === "xs"
      ? "px-2 py-1"
      : props.size === "md"
        ? "px-3.5 py-2"
        : "px-2.5 py-1.5";
  const textSize = () => (props.size === "xs" ? "text-[11px]" : "text-xs");

  return (
    <BaseButton
      disabled={props.disabled}
      onPress={props.onPress}
      testID={props.testID}
      accessibilityLabel={props.accessibilityLabel ?? props.label}
      accessibilityState={{ selected: variant() === "active" }}
      class={`flex-row items-center justify-center gap-1.5 rounded-(--radius) transition duration-150 motion-reduce:transition-none disabled:opacity-45 focus-visible:ring-2 focus-visible:ring-ring ${pad()} ${BTN_VARIANT[variant()]} ${props.class ?? ""}`}
    >
      <If when={props.icon}>
        {(name) => <Icon name={name()} size="xs" color={BTN_ICON_COLOR[variant()]} />}
      </If>
      <If when={props.label.length > 0}>
        <Text class={`${textSize()} ${BTN_TEXT[variant()]}`}>{props.label}</Text>
      </If>
      <If when={props.badge}>
        {(b) => (
          <View class="rounded-(--radius-sm) bg-muted px-1 py-0.5">
            <Text class="text-[10px] font-medium text-muted-foreground">{b()}</Text>
          </View>
        )}
      </If>
    </BaseButton>
  );
}

/** Semantic metadata or status pill badge. */
export function Badge(props: {
  label: string;
  tone?: "neutral" | "accent" | "success" | "warning";
  testID?: string;
  class?: string;
}) {
  const bg = () => {
    switch (props.tone ?? "neutral") {
      case "accent":
        return "bg-accent";
      case "success":
        return "bg-success/15";
      case "warning":
        return "bg-warning/15";
      default:
        return "bg-muted";
    }
  };
  const fg = () => {
    switch (props.tone ?? "neutral") {
      case "accent":
        return "text-accent-foreground";
      case "success":
        return "text-success";
      case "warning":
        return "text-warning";
      default:
        return "text-muted-foreground";
    }
  };
  return (
    <View
      testID={props.testID}
      class={`self-start rounded-(--radius-sm) px-2 py-0.5 ${bg()} ${props.class ?? ""}`}
    >
      <Text class={`text-[11px] font-medium ${fg()}`}>{props.label}</Text>
    </View>
  );
}

/** 1px semantic divider line. */
export function Separator(props: { class?: string }) {
  return <View class={`h-px w-full bg-border ${props.class ?? ""}`} />;
}

/** Styled Switch row wrapping `nsh/base` Switch. */
export function SwitchRow(props: {
  label: string;
  description?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  testID?: string;
}) {
  return (
    <BaseSwitch
      checked={props.checked}
      onChange={({ checked }) => props.onChange(checked)}
      accessibilityLabel={props.label}
      testID={props.testID}
      class="flex-row items-center justify-between gap-3 py-1"
      trackClass="w-9 rounded-full bg-border p-0.5 transition-colors duration-150 checked:bg-primary focus-visible:ring-2 focus-visible:ring-ring"
      thumbClass="size-4 rounded-full bg-card shadow-xs transition-transform duration-150 checked:translate-x-4"
    >
      <View class="flex-1 gap-0.5">
        <Text class="text-xs font-medium text-foreground">{props.label}</Text>
        <If when={props.description}>
          {(d) => <Text class="text-[11px] text-muted-foreground">{d()}</Text>}
        </If>
      </View>
    </BaseSwitch>
  );
}

/** Labeled numeric slider wrapping `nsh/base` Slider. */
export function SliderRow(props: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  format?: (value: number) => string;
  onChange: (value: number) => void;
  testID?: string;
}) {
  const formatted = () =>
    props.format ? props.format(props.value) : props.value.toFixed(2);
  return (
    <View class="gap-1">
      <View class="flex-row items-center justify-between">
        <Text class="text-xs font-medium text-foreground">{props.label}</Text>
        <Text class="text-[11px] text-muted-foreground">{formatted()}</Text>
      </View>
      <BaseSlider
        value={props.value}
        min={props.min}
        max={props.max}
        step={props.step ?? 0.01}
        accessibilityLabel={props.label}
        testID={props.testID}
        onChange={(e) => {
          if (typeof e.value === "number") props.onChange(e.value);
        }}
        trackClass="h-5 justify-center"
        indicatorClass="h-1.5 rounded-full bg-border"
        rangeClass="rounded-full bg-primary"
        thumbClass="size-3.5 rounded-full border border-segment-active-border bg-segment-active shadow-xs transition-transform duration-150 hover:scale-110 data-dragging:scale-110 focus-visible:ring-2 focus-visible:ring-ring"
      />
    </View>
  );
}

export interface SegmentedOption<T extends string = string> {
  value: T;
  label: string;
  icon?: IconName;
  testID?: string;
}

/** Segmented control built on `nsh/base` Tabs + Tab with native sliding indicator. */
export function SegmentedControl<T extends string = string>(props: {
  options: readonly SegmentedOption<T>[];
  value: T;
  onChange: (value: T) => void;
  accessibilityLabel?: string;
  class?: string;
}) {
  return (
    <View desktop={{ windowDrag: false }}>
      <Tabs
        orientation="horizontal"
        accessibilityLabel={props.accessibilityLabel}
        class={`flex-row items-center gap-0.5 rounded-(--radius) border border-border bg-segment-track p-0.5 ${props.class ?? ""}`}
        indicatorClass="inset-y-0.5 rounded-(--radius-sm) border border-segment-active-border bg-segment-active shadow-xs"
      >
        <Each of={props.options} key={(opt) => opt.value}>
          {(opt) => {
            const selected = () => props.value === opt().value;
            return (
              <Tab
                selected={selected()}
                accessibilityLabel={opt().label}
                testID={opt().testID}
                onPress={() => props.onChange(opt().value)}
                class="flex-1 flex-row items-center justify-center gap-1.5 rounded-(--radius-sm) px-2.5 py-1 transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring"
              >
                <If when={opt().icon}>
                  {(name) => (
                    <Icon
                      name={name()}
                      size="xs"
                      color={selected() ? "foreground" : "muted-foreground"}
                    />
                  )}
                </If>
                <Text
                  class={`text-xs ${
                    selected()
                      ? "font-semibold text-foreground"
                      : "font-medium text-muted-foreground"
                  }`}
                >
                  {opt().label}
                </Text>
              </Tab>
            );
          }}
        </Each>
      </Tabs>
    </View>
  );
}
