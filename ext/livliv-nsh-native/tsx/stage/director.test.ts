import { expect, test } from "nsh/test";
import {
  type AvatarDirectorTarget,
  type PerformanceScript,
  StageDirector,
  wavDurationMs,
} from "./director";

interface MockCallLog {
  expressions: Array<{ id: string | null; weight: number }>;
  stopSpeakingCount: number;
  lookAtCount: number;
  awayValues: boolean[];
  speakCount: number;
  lipSyncCount: number;
  speaking: boolean;
  disposed: boolean;
}

function makeMockTarget(opts?: { hasMotion?: boolean }): {
  target: AvatarDirectorTarget;
  log: MockCallLog;
} {
  const log: MockCallLog = {
    expressions: [],
    stopSpeakingCount: 0,
    lookAtCount: 0,
    awayValues: [],
    speakCount: 0,
    lipSyncCount: 0,
    speaking: false,
    disposed: false,
  };
  const guard = () => {
    if (log.disposed) throw new Error("target already disposed");
  };
  const target: AvatarDirectorTarget = {
    get speaking() {
      guard();
      return log.speaking;
    },
    setExpression(id, weight) {
      guard();
      log.expressions.push({ id, weight });
      return true;
    },
    act() {
      guard();
    },
    lookAt() {
      guard();
      log.lookAtCount += 1;
    },
    blink() {
      guard();
    },
    setAway(on) {
      guard();
      log.awayValues.push(on);
    },
    async speak() {
      guard();
      log.speakCount += 1;
      log.speaking = true;
    },
    async lipSync() {
      guard();
      log.lipSyncCount += 1;
      log.speaking = true;
    },
    stopSpeaking() {
      guard();
      log.stopSpeakingCount += 1;
      log.speaking = false;
    },
    clearMouth() {
      guard();
    },
    ...(opts?.hasMotion ? { setMotion: () => true } : {}),
  };
  return { target, log };
}

function makeSilentPcmWav(durationMs: number, sampleRate = 24000): Uint8Array {
  const frames = Math.round((durationMs / 1000) * sampleRate);
  const dataLen = frames * 2;
  const buf = new ArrayBuffer(44 + dataLen);
  const view = new DataView(buf);
  view.setUint32(0, 0x52494646, false); // RIFF
  view.setUint32(4, 36 + dataLen, true);
  view.setUint32(8, 0x57415645, false); // WAVE
  view.setUint32(12, 0x666d7420, false); // fmt 
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // mono
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true); // byteRate
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  view.setUint32(36, 0x64617461, false); // data
  view.setUint32(40, dataLen, true);
  return new Uint8Array(buf);
}

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

test("wavDurationMs parses valid PCM WAV duration and rejects garbage", () => {
  expect(wavDurationMs(makeSilentPcmWav(1250))).toBe(1250);
  expect(wavDurationMs(new Uint8Array([1, 2, 3]))).toBe(null);
});

test("StageDirector.playLine snaps 2.5D weight, resets expression on speech end, and omits default Kujira speaker", async () => {
  const director = new StageDirector();
  const { target, log } = makeMockTarget();
  const cbEvents: Array<{ id: string; weight: number }> = [];
  let completed = false;

  await director.playLine(
    target,
    {
      text: "你好世界",
      wav: makeSilentPcmWav(500),
      expressionId: "smile",
      weight: 0.5, // in 2.5D (0.3, 0.7) danger zone -> must snap to 1.0
      holdMs: 50,
    },
    {
      playAudio: false,
      onExpressionChange: (id, weight) => cbEvents.push({ id, weight }),
      onComplete: () => {
        completed = true;
      },
    },
  );

  expect(log.lipSyncCount).toBe(1);
  expect(log.speakCount).toBe(0);
  expect(log.expressions).toEqual([{ id: "smile", weight: 1.0 }]);
  expect(cbEvents).toEqual([{ id: "smile", weight: 1.0 }]);
  expect(director.subtitleMeta()?.speaker).toBe(undefined);
  expect(director.playing()).toBe(true);

  // Simulate speech finishing on the native player; director should reset expression promptly.
  log.speaking = false;
  await wait(160);

  expect(completed).toBe(true);
  expect(director.playing()).toBe(false);
  expect(log.expressions).toEqual([
    { id: "smile", weight: 1.0 },
    { id: null, weight: 0 },
  ]);
  expect(cbEvents).toEqual([
    { id: "smile", weight: 1.0 },
    { id: "", weight: 0 },
  ]);

  // After natural completion, stop() must not touch a disposed previous target.
  log.disposed = true;
  director.stop({ keepEffect: true, resetExpression: true });
  expect(log.stopSpeakingCount).toBe(0);
});

test("StageDirector.playLine keeps fractional weights on 3D VRM targets and resets expression on stop()", async () => {
  const director = new StageDirector({ defaultSpeaker: "Nova" });
  const { target, log } = makeMockTarget({ hasMotion: true });
  const cbEvents: Array<{ id: string; weight: number }> = [];

  await director.playLine(
    target,
    {
      text: "Testing VRM blendshape",
      wav: makeSilentPcmWav(800),
      expressionId: "happy",
      weight: 0.45,
    },
    {
      playAudio: false,
      onExpressionChange: (id, weight) => cbEvents.push({ id, weight }),
    },
  );

  expect(director.subtitleMeta()?.speaker).toBe("Nova");
  expect(log.expressions).toEqual([{ id: "happy", weight: 0.45 }]);

  // Calling stop() with no args still resets the expression applied by playLine.
  director.stop();
  expect(log.stopSpeakingCount).toBe(1);
  expect(log.expressions).toEqual([
    { id: "happy", weight: 0.45 },
    { id: null, weight: 0 },
  ]);
  expect(cbEvents).toEqual([
    { id: "happy", weight: 0.45 },
    { id: "", weight: 0 },
  ]);
});

test("StageDirector.playScript clears activeTarget and passes weight 0 on natural completion", async () => {
  const director = new StageDirector();
  const { target, log } = makeMockTarget();
  const cbEvents: Array<{ id: string; weight: number }> = [];
  let completedId = "";

  const script: PerformanceScript = {
    id: "mini",
    title: "Mini",
    subtitle: "Mini",
    mood: "Calm",
    effect: "none",
    line: "Hi",
    durationMs: 40,
    cues: [{ atMs: 0, expression: { id: "shy", weight: 1.0 } }],
  };

  await director.playScript(target, script, {
    playAudio: false,
    onExpressionChange: (id, weight) => cbEvents.push({ id, weight }),
    onComplete: (id) => {
      completedId = id;
    },
  });

  // SCRIPT_TAIL_MS is 950ms + 40ms duration.
  await wait(1100);

  expect(completedId).toBe("mini");
  expect(director.playing()).toBe(false);
  expect(cbEvents).toEqual([
    { id: "shy", weight: 1.0 },
    { id: "", weight: 0 },
  ]);

  // Dispose target and verify stop() does not throw or touch the stale target.
  log.disposed = true;
  director.stop();
  expect(log.stopSpeakingCount).toBe(0);
});

test("StageDirector.popReaction clears reaction after durationMs without leaking timers", async () => {
  const director = new StageDirector();
  director.popReaction({ label: "Pinch", durationMs: 40 });
  expect(director.reactions().length).toBe(1);
  await wait(90);
  expect(director.reactions().length).toBe(0);
  // Internal timer set should be empty after firing.
  expect((director as unknown as { timers: Set<unknown> }).timers.size).toBe(0);
});
