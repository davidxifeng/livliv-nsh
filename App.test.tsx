// `nsh test` runs this headless (where GPU views do not render pixels), and
// `nsh test --target macos` runs in a real AppKit window verifying Metal frames.
import { expect, open, test, type App } from "nsh/test";
import kujiraPackageUrl from "./assets/p01.livliv?url";
import tinyVrmUrl from "./ext/livliv-nsh-native/tests/golden/vrm/tiny1-drive.vrm?url";
import { buildMinimalVrmaGlb } from "./tests/helpers/minimalVrma";

function findText(app: App, pattern: RegExp): string | undefined {
  return app.texts().find((t) => pattern.test(t));
}

function viewCount(app: App): number {
  const m = app.texts().join("\n").match(/(\d+) views?/);
  return m ? Number(m[1]) : 0;
}

function hasGpuFrames(app: App): boolean {
  return /\d+ fps|\d+ frames/.test(app.texts().join("\n"));
}

async function openStudio(): Promise<App> {
  const app = await open("./App.tsx", { platform: "macos", width: 1180, height: 760 });
  await app.waitUntil(() => findText(app, /^Kujira · /) !== undefined);
  return app;
}

async function switchToDefaultVrm(app: App): Promise<void> {
  await app.press("id:mode-vrm");
  await app.waitUntil(() => findText(app, /expressions \(VRM\)$/) !== undefined, {
    timeout: 10000,
  });
}

test("loads Kujira with localized expressions and drives face, gaze, and away state", async () => {
  const app = await openStudio();
  expect(findText(app, /^Kujira · /)).toBe("Kujira · 1024×1536 · 42 layers · 2 soft parts");
  await app.waitFor("Pinch cheeks");
  await app.waitFor("樱吹雪 · 元气开场");
  await app.waitFor("秋日枫叶 · 傲娇鼓脸");

  // Face tab: localized expression labels from p01.livliv (including custom x_* expressions).
  await app.press("id:tab-expressions");
  await app.waitFor("笑");
  await app.waitFor("害羞");
  await app.waitFor("鼓脸");
  await app.waitFor("无语");

  // 2.5D mode hides continuous expression weight slider so patches never park in (0.3, 0.7).
  expect(app.shows("id:expr-weight")).toBe(false);
  expect(app.accessibility("id:expr-neutral")?.selected).toBe(true);

  await app.press("id:expr-shy");
  expect(app.accessibility("id:expr-shy")?.selected).toBe(true);
  expect(app.accessibility("id:expr-neutral")?.selected).toBe(false);

  await app.press("id:act-nod");
  await app.press("id:gaze-left");
  expect(app.accessibility("id:gaze-left")?.selected).toBe(true);

  // Enabling Doze / Away clears active 2.5D expression so closed eyelids don't overlap a patch.
  await app.press("id:away");
  expect(app.accessibility("id:away")?.checked).toBe("true");
  expect(app.accessibility("id:expr-neutral")?.selected).toBe(true);
  expect(app.accessibility("id:expr-shy")?.selected).toBe(false);

  await app.press("id:away");
  expect(app.accessibility("id:away")?.checked).toBe("false");
});

test("runs Kujira choreography with GPU particles, reactions, subtitles, and clean stop", async () => {
  const app = await openStudio();

  // Start silent choreography (sakura-greeting) so headless & CI tests stay quiet.
  await app.press("id:script-silent-sakura-greeting");
  await app.waitFor("id:stage-subtitle-card");
  await app.waitFor("id:stage-particle-shader");
  await app.waitFor("元气满满");
  await app.waitUntil(() => findText(app, /^Speaking$/) !== undefined, { timeout: 4000 });
  expect(app.accessibility("id:active-effect-badge")?.name).toBe("樱吹雪");

  // Switch ambient particle effect directly and verify the stage badge updates.
  await app.press("id:effect-maple");
  expect(app.accessibility("id:active-effect-badge")?.name).toBe("枫叶");
  await app.press("id:effect-snow");
  expect(app.accessibility("id:active-effect-badge")?.name).toBe("落雪");
  await app.press("id:effect-confetti");
  expect(app.accessibility("id:active-effect-badge")?.name).toBe("撒花");

  // Stop clears subtitle, particles, and effect badge cleanly.
  await app.press("id:show-stop");
  expect(app.shows("id:stage-subtitle-card")).toBe(false);
  expect(app.shows("id:stage-particle-shader")).toBe(false);
  expect(app.shows("id:active-effect-badge")).toBe(false);
});

test("drives silent voice lip-sync via StageDirector.playLine and resets expression on stop", async () => {
  const app = await openStudio();

  await app.press("id:tab-voice");
  await app.waitFor("kikyo 中文情绪语音库 (VoxCPM2)");
  await app.press("id:voice-clip-celebrate");
  await app.press("id:voice-lipsync");
  await app.waitUntil(() => findText(app, /^Speaking$/) !== undefined, { timeout: 4000 });
  await app.waitFor("id:stage-subtitle-card");

  // Clip's mood expression ("laugh") is active during playback.
  await app.press("id:tab-expressions");
  expect(app.accessibility("id:expr-laugh")?.selected).toBe(true);
  expect(app.accessibility("id:expr-neutral")?.selected).toBe(false);

  // Stopping voice clears subtitle/speech AND returns expression to neutral (AGENTS §4).
  await app.press("id:tab-voice");
  await app.press("id:voice-stop");
  expect(app.shows("id:stage-subtitle-card")).toBe(false);
  expect(findText(app, /^Speaking$/)).toBeUndefined();

  await app.press("id:tab-expressions");
  expect(app.accessibility("id:expr-neutral")?.selected).toBe(true);
  expect(app.accessibility("id:expr-laugh")?.selected).toBe(false);
});

test("stops speech and clears expression on mode switch and scopes weight slider to VRM", async () => {
  const app = await openStudio();

  // Start silent voice lip-sync on Kujira (applies "laugh" expression + subtitle).
  await app.press("id:tab-voice");
  await app.press("id:voice-clip-celebrate");
  await app.press("id:voice-lipsync");
  await app.waitUntil(() => findText(app, /^Speaking$/) !== undefined, { timeout: 4000 });
  await app.waitFor("id:stage-subtitle-card");

  // Switching to VRM mid-speech stops speech/subtitle and clears Kujira's expression.
  await switchToDefaultVrm(app);
  expect(app.shows("id:stage-subtitle-card")).toBe(false);
  expect(findText(app, /^Speaking$/)).toBeUndefined();

  // VRM mode exposes continuous expression intensity slider.
  await app.press("id:tab-expressions");
  expect(app.shows("id:expr-weight")).toBe(true);
  expect(app.accessibility("id:expr-neutral")?.selected).toBe(true);

  // Switching back to 2.5D hides the slider and leaves Kujira cleanly at neutral.
  await app.press("id:mode-livliv");
  await app.waitUntil(() => findText(app, /^Kujira · /) !== undefined);
  expect(app.shows("id:expr-weight")).toBe(false);
  expect(app.accessibility("id:expr-neutral")?.selected).toBe(true);
});

test("toggles rig framing and play/pause state", async () => {
  const app = await openStudio();

  await app.press("id:tab-rig");
  await app.waitFor("Portrait Head Focus");
  expect(app.accessibility("id:view-head-portrait")?.checked).toBe("false");
  await app.press("id:view-head-portrait");
  expect(app.accessibility("id:view-head-portrait")?.checked).toBe("true");

  await app.press("id:play");
  await app.waitFor("Play");
  await app.press("id:play");
  await app.waitFor("Pause");
});

test("switches to VRM 3D mode with expressions, full-body motions, and framing presets", async () => {
  const app = await openStudio();
  await switchToDefaultVrm(app);

  await app.press("id:tab-expressions");
  await app.waitFor("id:expr-happy");
  await app.press("id:expr-happy");
  expect(app.accessibility("id:expr-happy")?.selected).toBe(true);
  await app.press("id:act-hop");

  // Bundled VRMA clips & built-in full-body motions auto-switch framing to Full Body.
  await app.waitFor("Greeting Wave · 4.0s");
  await app.waitFor("Rhythm Groove · 4.8s");
  expect(app.enabled("id:vrm-motion-stop")).toBe(false);
  await app.press("id:vrm-motion-walk");
  expect(app.enabled("id:vrm-motion-stop")).toBe(true);
  expect(app.accessibility("id:vrm-motion-walk")?.selected).toBe(true);

  await app.press("id:tab-rig");
  await app.waitFor("id:vrm-fit-full");
  expect(app.accessibility("id:vrm-fit-full")?.selected).toBe(true);
  await app.press("id:vrm-fit-bust");
  expect(app.accessibility("id:vrm-fit-bust")?.selected).toBe(true);

  await app.press("id:tab-expressions");
  await app.press("id:vrm-motion-stop");
  expect(app.enabled("id:vrm-motion-stop")).toBe(false);

  await app.press("id:mode-livliv");
  await app.waitUntil(() => findText(app, /^Kujira · /) !== undefined);
});

test("loads multiple .vrma clips with distinct names and plays choreography queue", async () => {
  const app = await openStudio();
  await switchToDefaultVrm(app);

  await app.press("id:tab-expressions");
  await app.waitFor("Loaded .vrma Clips (2)");

  const glb = buildMinimalVrmaGlb(1.2);
  app.onPick(() => [
    { name: "appearing-7KKFBBJ2.vrma", data: glb },
    { name: "waiting-3ESXHYFP.vrma", data: glb },
  ]);
  await app.press("id:vrm-load-vrma");
  await app.waitFor("Loaded .vrma Clips (4)");
  await app.waitFor("appearing · 1.2s");
  await app.waitFor("waiting · 1.2s");
  await app.waitFor("Motion Choreography (动作编排 · 2)");
  await app.press("id:vrm-queue-play");
  expect(app.enabled("id:vrm-motion-stop")).toBe(true);
  await app.press("id:vrm-motion-stop");
  expect(app.enabled("id:vrm-motion-stop")).toBe(false);
});

test("opens local .vrm and .livliv files via Picker without errors or stale playback", async () => {
  const app = await openStudio();

  const vrmBytes = new Uint8Array(await (await fetch(tinyVrmUrl)).arrayBuffer());
  app.onPick(() => [{ name: "tiny1-drive.vrm", data: vrmBytes }]);
  await app.press("id:open-file");
  await app.waitUntil(() => findText(app, /^Tiny · \d+ expressions \(VRM\)$/) !== undefined);

  const livlivBytes = new Uint8Array(await (await fetch(kujiraPackageUrl)).arrayBuffer());
  app.onPick(() => [{ name: "p01.livliv", data: livlivBytes }]);
  await app.press("id:open-file");
  await app.waitUntil(() => findText(app, /^Kujira · /) !== undefined);
  expect(findText(app, /Load failed|Cannot open|error/i)).toBeUndefined();
});

test("opens and closes floating Desktop Pet window and toggles click-through", async () => {
  const app = await openStudio();

  // Headless + macOS coverage: open pet window, toggle click-through, and close cleanly.
  expect(app.window("pet").state()).toBeNull();
  await app.press("id:pet");
  await app.waitUntil(() => app.window("pet").state() !== null);
  expect(app.windowIds()).toContain("pet");
  await app.waitFor("Close Pet");

  await app.press("id:tab-rig");
  await app.waitFor("已开启");
  expect(app.enabled("id:pet-pos-br")).toBe(true);
  expect(app.accessibility("id:pet-click-through")?.checked).toBe("false");
  await app.press("id:pet-click-through");
  expect(app.accessibility("id:pet-click-through")?.checked).toBe("true");
  await app.press("id:pet-click-through");
  expect(app.accessibility("id:pet-click-through")?.checked).toBe("false");

  await app.press("id:pet");
  await app.waitUntil(() => app.window("pet").state() === null);
  await app.waitFor("Desktop Pet");
  await app.waitFor("未开启");
  expect(app.enabled("id:pet-pos-br")).toBe(false);

  // macOS GPU verification: confirm multi-view rendering & in-memory screenshot capture without stray PNG files.
  for (let i = 0; i < 20 && !hasGpuFrames(app); i++) await app.wait(100);
  if (!hasGpuFrames(app)) {
    return;
  }

  await app.press("id:tab-show");
  await app.press("id:script-silent-sakura-greeting");
  await app.waitFor("id:stage-subtitle-card");
  await app.wait(400);
  const mainPng = await app.screenshot();
  expect(mainPng.byteLength).toBeGreaterThan(1000);

  expect(viewCount(app)).toBe(1);
  await app.press("id:pet");
  await app.waitUntil(() => viewCount(app) === 2, { timeout: 10000 });
  const petPng = await app.window("pet").screenshot();
  expect(petPng.byteLength).toBeGreaterThan(1000);
  await app.press("id:pet");
  await app.waitUntil(() => viewCount(app) === 1);
  expect(app.window("pet").state()).toBeNull();
});
