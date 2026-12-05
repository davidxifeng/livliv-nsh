import { signal } from "nsh";
import type { ReactionGlyph } from "./glyphs";
import type { StageEffectKind } from "./particles.wgsl";

const DEFAULT_REACTION_DURATION_MS = 2200;
const SUBTITLE_CHAR_MS = 145;
const SUBTITLE_TICK_MS = 45;
const SUBTITLE_DEFAULT_HOLD_MS = 1200;
const SCRIPT_SUBTITLE_HOLD_MS = 900;
const SCRIPT_TAIL_MS = 950;
const SPEECH_POLL_MS = 100;
const SPEECH_WATCHDOG_SLACK_MS = 2000;

export type ReactionAnchor = "top-left" | "top-right" | "mid-left" | "mid-right";

export type ReactionTone = "accent" | "rose" | "warm" | "cool";

export interface ReactionSpec {
  id: string;
  label: string;
  glyph?: ReactionGlyph;
  anchor?: ReactionAnchor;
  tone?: ReactionTone;
  /** Lifetime in milliseconds (default 2200). */
  durationMs?: number;
}

/** Static metadata for the currently visible subtitle banner. */
export interface SubtitleMeta {
  speaker?: string;
  mood?: string;
  fullText: string;
}

export interface SubtitleState {
  speaker?: string;
  mood?: string;
  fullText: string;
  visibleText: string;
  progress: number;
  speaking: boolean;
}

/** Unified avatar control surface satisfied by both `Player` (2.5D) and `VrmBody` (3D). */
export interface AvatarDirectorTarget {
  setExpression(id: string | null, weight: number): boolean;
  act(id: string, strength: number): void;
  lookAt(x: number | null, y: number): void;
  blink(): void;
  setAway(on: boolean): void;
  speak(bytes: Uint8Array): Promise<void>;
  lipSync(bytes: Uint8Array): Promise<void>;
  stopSpeaking(): void;
  clearMouth(): void;
  readonly speaking?: boolean;
  setMotion?(id: string | null): boolean;
  stopMotion?(): void;
}

export type AvatarActionId = "nod" | "shake" | "tilt" | "hop" | "shy";

/** One timed beat inside a choreography script. */
export interface PerformanceCue {
  /** Offset from script start in milliseconds. */
  atMs: number;
  expression?: { id: string | null; weight?: number };
  action?: { id: AvatarActionId; strength?: number };
  gaze?: { x: number | null; y: number };
  blink?: boolean;
  away?: boolean;
  effect?: StageEffectKind;
  effectIntensity?: number;
  reaction?: Omit<ReactionSpec, "id">;
  /** Optional full-body motion id (e.g. `"walk"`, `"dance"`, or loaded `"vrma:*"` clip id). */
  motion?: string | null;
  /** Optional subtitle override for multi-line scripts. */
  subtitle?: string;
}

/** A complete pre-choreographed performance combining voice, expressions, actions, gaze, and stage effects. */
export interface PerformanceScript {
  id: string;
  title: string;
  subtitle: string;
  mood: string;
  speaker?: string;
  effect: StageEffectKind;
  effectIntensity?: number;
  voiceId?: string;
  /** Spoken line shown in the animated subtitle bubble. */
  line: string;
  /** Total duration in milliseconds. */
  durationMs: number;
  /** Whether to ease the expression back to neutral when the script finishes naturally. Default: `true`. */
  resetExpressionOnComplete?: boolean;
  cues: readonly PerformanceCue[];
}

export interface RunPerformanceOptions {
  /** Whether to play audio aloud (`speak`) vs silent mouth animation (`lipSync`). Default: `true`. */
  playAudio?: boolean;
  /** Resolves `script.voiceId` to WAV bytes. */
  resolveVoice?: (voiceId: string) => Promise<Uint8Array | null>;
  /** Called whenever expression state changes so host UI stays in sync. */
  onExpressionChange?: (id: string, weight: number) => void;
  /** Called whenever `away` changes so host UI stays in sync. */
  onAwayChange?: (away: boolean) => void;
  /** Called when the performance completes naturally (not cancelled). */
  onComplete?: (scriptId: string) => void;
}

/** Specification for a single spoken line played via `StageDirector.playLine`. */
export interface PlayLineSpec {
  /** Spoken text shown in the animated subtitle banner. */
  text: string;
  /** Optional 16-bit PCM WAV audio for speech / lip-sync. */
  wav?: Uint8Array | null;
  /** Alias for `wav`. */
  bytes?: Uint8Array | null;
  /** Optional speaker label (falls back to `StageDirector`'s `defaultSpeaker` if set). */
  speaker?: string;
  /** Optional mood badge displayed beside the speaker label. */
  mood?: string;
  /** Optional expression id applied for the line and reset to neutral when speech ends or stops. */
  expressionId?: string | null;
  /**
   * Expression weight (`0..1`, default `1.0`).
   * For 2.5D targets, non-zero weights are snapped to `1.0` so full-face expression patches never
   * park in the `(0.3, 0.7)` crossfade zone.
   */
  weight?: number;
  /** Expected duration in milliseconds; inferred from WAV header or text length when omitted. */
  durationMs?: number;
  /** Time in milliseconds to keep the completed subtitle visible after speech ends (default `1200`). */
  holdMs?: number;
  /** Optional ambient GPU particle effect to activate for the line. */
  effect?: StageEffectKind;
  effectIntensity?: number;
  /** Optional floating reaction badge spawned when the line starts. */
  reaction?: Omit<ReactionSpec, "id">;
  /** Whether to reset the applied expression to neutral when speech ends or is stopped. Default: `true`. */
  resetExpressionOnComplete?: boolean;
}

export interface PlayLineOptions {
  /** Whether to play audio aloud (`speak`) vs silent mouth animation (`lipSync`). Default: `true`. */
  playAudio?: boolean;
  /**
   * Snap sustained non-zero expression weights to `1.0` for 2.5D LivLiv targets (prevents double-eye
   * ghosting in `(0.3, 0.7)`). Defaults to `true` when `target.setMotion` is absent (2.5D `Player`),
   * and `false` for 3D VRM targets.
   */
  snap25DWeight?: boolean;
  /** Called whenever expression state changes (including reset to `("", 0)` on end or stop). */
  onExpressionChange?: (id: string, weight: number) => void;
  /** Called whenever `away` changes. */
  onAwayChange?: (away: boolean) => void;
  /** Called when the line finishes naturally (not cancelled by `stop()`). */
  onComplete?: () => void;
}

export interface StageDirectorOptions {
  /** Optional default speaker name used when a script or line omits `speaker`. */
  defaultSpeaker?: string;
}

/** Parses duration in milliseconds from a RIFF/WAVE PCM header, or returns `null` if invalid. */
export function wavDurationMs(bytes: Uint8Array): number | null {
  if (bytes.byteLength < 44) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  // "RIFF" ... "WAVE"
  if (
    view.getUint32(0, false) !== 0x52494646 ||
    view.getUint32(8, false) !== 0x57415645
  ) {
    return null;
  }
  let at = 12;
  let byteRate = 0;
  let dataLen = -1;
  while (at + 8 <= bytes.byteLength) {
    const id = view.getUint32(at, false);
    const chunkLen = view.getUint32(at + 4, true);
    const bodyStart = at + 8;
    const avail = Math.max(0, bytes.byteLength - bodyStart);
    if (id === 0x666d7420 /* "fmt " */ && chunkLen >= 16 && avail >= 16) {
      byteRate = view.getUint32(bodyStart + 8, true);
    } else if (id === 0x64617461 /* "data" */) {
      dataLen = Math.min(chunkLen, avail);
    }
    if (byteRate > 0 && dataLen >= 0) {
      return Math.round((dataLen / byteRate) * 1000);
    }
    const advance = 8 + chunkLen + (chunkLen & 1);
    if (advance <= 8) break;
    at += advance;
  }
  return null;
}

/** Precomputes UTF-16 code-unit end offsets for each Unicode code point so slicing avoids `Array.join`. */
function codePointEndOffsets(text: string): number[] {
  const ends: number[] = [0];
  let idx = 0;
  while (idx < text.length) {
    const cp = text.codePointAt(idx)!;
    idx += cp > 0xffff ? 2 : 1;
    ends.push(idx);
  }
  return ends;
}

function normalizeExpressionWeight(rawWeight: number, snap25D: boolean): number {
  const clamped = Math.max(0, Math.min(1, Number.isFinite(rawWeight) ? rawWeight : 1));
  if (!snap25D) return clamped;
  return clamped > 0 ? 1.0 : 0.0;
}

/**
 * Reactive director managing avatar choreography timelines, single spoken lines with
 * automatic post-speech expression cleanup, animated speech subtitles, floating reaction
 * callouts, and GPU ambient particle effects.
 */
export class StageDirector {
  readonly effect = signal<StageEffectKind>("none");
  readonly effectIntensity = signal<number>(1.0);
  readonly activeScriptId = signal<string | null>(null);
  readonly playing = signal<boolean>(false);
  readonly subtitle = signal<SubtitleState | null>(null);
  /** Fine-grained subtitle signals for zero-churn overlay rendering. */
  readonly subtitleMeta = signal<SubtitleMeta | null>(null);
  readonly subtitleText = signal<string>("");
  readonly subtitleSpeaking = signal<boolean>(false);
  readonly subtitleProgressPct = signal<number>(0);
  readonly reactions = signal<readonly ReactionSpec[]>([]);

  private readonly defaultSpeaker?: string;
  private runSeq = 0;
  private reactionSeq = 0;
  private timers = new Set<ReturnType<typeof setTimeout>>();
  private subtitleInterval: ReturnType<typeof setInterval> | null = null;
  private subtitleHoldTimer: ReturnType<typeof setTimeout> | null = null;
  private speechPollInterval: ReturnType<typeof setInterval> | null = null;
  private activeTarget: AvatarDirectorTarget | null = null;
  private activeOnExpressionChange: ((id: string, weight: number) => void) | null = null;
  private lineAppliedExpression = false;

  constructor(options?: StageDirectorOptions) {
    this.defaultSpeaker = options?.defaultSpeaker;
  }

  /** Sets the active ambient GPU particle effect immediately. */
  setEffect(kind: StageEffectKind, intensity?: number) {
    this.effect.set(kind);
    if (typeof intensity === "number") {
      this.effectIntensity.set(Math.max(0.2, Math.min(1.5, intensity)));
    }
  }

  /** Spawns a floating reaction pill near the avatar that automatically fades out. */
  popReaction(spec: Omit<ReactionSpec, "id">) {
    const id = `r-${++this.reactionSeq}`;
    const durationMs = spec.durationMs ?? DEFAULT_REACTION_DURATION_MS;
    const item: ReactionSpec = {
      id,
      label: spec.label,
      glyph: spec.glyph ?? "sparkle",
      anchor: spec.anchor ?? (this.reactionSeq % 2 === 0 ? "top-right" : "top-left"),
      tone: spec.tone ?? "accent",
      durationMs,
    };
    const next = [...this.reactions().slice(-3), item];
    this.reactions.set(next);

    this.scheduleTimer(() => {
      this.reactions.set(this.reactions().filter((r) => r.id !== id));
    }, durationMs);
  }

  /** Shows a kinetic typewriter subtitle banner near the lower avatar stage. */
  showSubtitle(
    text: string,
    opts?: { speaker?: string; mood?: string; durationMs?: number; holdMs?: number },
  ) {
    this.clearSubtitleTimers();
    const charEnds = codePointEndOffsets(text);
    const charCount = charEnds.length - 1;
    const totalMs = Math.max(800, opts?.durationMs ?? charCount * SUBTITLE_CHAR_MS);
    const revealMs = Math.max(600, totalMs * 0.84);
    const holdMs = opts?.holdMs ?? SUBTITLE_DEFAULT_HOLD_MS;
    const startedAt = Date.now();
    const speaker = opts?.speaker ?? this.defaultSpeaker;
    const mood = opts?.mood;

    const initialCount = Math.min(charCount, 1);
    let lastCount = initialCount;
    let lastSpeaking = true;
    let lastPct = 4;
    let lastVisible = text.slice(0, charEnds[initialCount]);

    this.subtitleMeta.set({ speaker, mood, fullText: text });
    this.subtitleText.set(lastVisible);
    this.subtitleSpeaking.set(true);
    this.subtitleProgressPct.set(lastPct);
    this.subtitle.set({
      speaker,
      mood,
      fullText: text,
      visibleText: lastVisible,
      progress: 0.04,
      speaking: true,
    });

    this.subtitleInterval = setInterval(() => {
      const elapsed = Date.now() - startedAt;
      const frac = Math.min(1, elapsed / revealMs);
      const count = Math.max(1, Math.min(charCount, Math.ceil(frac * charCount)));
      const speaking = elapsed < totalMs;
      const progress = Math.min(1, elapsed / totalMs);
      const pct = Math.round(progress * 100);

      let changed = false;
      if (count !== lastCount) {
        lastCount = count;
        lastVisible = text.slice(0, charEnds[count]);
        this.subtitleText.set(lastVisible);
        changed = true;
      }
      if (speaking !== lastSpeaking) {
        lastSpeaking = speaking;
        this.subtitleSpeaking.set(speaking);
        changed = true;
      }
      if (pct !== lastPct) {
        lastPct = pct;
        this.subtitleProgressPct.set(pct);
        changed = true;
      }
      if (changed) {
        this.subtitle.set({
          speaker,
          mood,
          fullText: text,
          visibleText: lastVisible,
          progress,
          speaking,
        });
      }

      // Once speech and reveal are complete, stop the 45ms ticker and wait out `holdMs` with one timer.
      if (!speaking && count >= charCount) {
        if (this.subtitleInterval !== null) {
          clearInterval(this.subtitleInterval);
          this.subtitleInterval = null;
        }
        const remainingHold = Math.max(0, totalMs + holdMs - elapsed);
        this.subtitleHoldTimer = setTimeout(() => {
          this.subtitleHoldTimer = null;
          this.resetSubtitleSignals();
        }, remainingHold);
      }
    }, SUBTITLE_TICK_MS);
  }

  /** Clears the active subtitle immediately. */
  clearSubtitle() {
    this.clearSubtitleTimers();
    this.resetSubtitleSignals();
  }

  /** Cancels any running choreography script or spoken line, stops speech, and restores gaze/away state. */
  stop(opts?: { keepEffect?: boolean; resetExpression?: boolean }) {
    this.runSeq += 1;
    for (const t of this.timers) {
      clearTimeout(t);
    }
    this.timers.clear();
    this.clearSubtitleTimers();
    this.clearSpeechPoll();
    this.resetSubtitleSignals();
    this.reactions.set([]);
    this.playing.set(false);
    this.activeScriptId.set(null);

    const target = this.activeTarget;
    const onExpressionChange = this.activeOnExpressionChange;
    const shouldResetExpr =
      opts?.resetExpression === true ||
      (this.lineAppliedExpression && opts?.resetExpression !== false);

    this.activeTarget = null;
    this.activeOnExpressionChange = null;
    this.lineAppliedExpression = false;

    if (target) {
      try {
        target.stopSpeaking();
        target.setAway(false);
        target.lookAt(null, 0);
        if (shouldResetExpr) {
          target.setExpression(null, 0);
        }
      } catch {
        // Target may already have been disposed by the host.
      }
      if (shouldResetExpr) {
        onExpressionChange?.("", 0);
      }
    }
    if (!opts?.keepEffect) {
      this.effect.set("none");
    }
  }

  /**
   * Speaks a single line (or runs silent lip-sync when `playAudio === false` / no WAV is supplied),
   * shows the animated subtitle, optionally applies an expression, and automatically resets that
   * expression back to neutral when speech ends or `stop()` is called.
   *
   * Resolves once audio/lip-sync has been started and completion tracking is scheduled (not when
   * the line finishes; use `options.onComplete` or observe `playing()` for completion).
   */
  async playLine(
    target: AvatarDirectorTarget,
    line: PlayLineSpec,
    options?: PlayLineOptions,
  ): Promise<void> {
    this.stop({ keepEffect: true });
    const myRun = ++this.runSeq;
    this.activeTarget = target;
    this.activeOnExpressionChange = options?.onExpressionChange ?? null;
    this.playing.set(true);

    target.clearMouth();
    target.setAway(false);
    options?.onAwayChange?.(false);

    if (line.effect) {
      this.setEffect(line.effect, line.effectIntensity);
    }
    if (line.reaction) {
      this.popReaction(line.reaction);
    }

    const snap25D = options?.snap25DWeight ?? typeof target.setMotion !== "function";
    const shouldResetExpr = line.resetExpressionOnComplete !== false;
    let appliedExpr = false;

    if (line.expressionId !== undefined) {
      const effectiveWeight =
        line.expressionId === null
          ? 0
          : normalizeExpressionWeight(line.weight ?? 1.0, snap25D);
      if (line.expressionId === null || effectiveWeight === 0) {
        target.setExpression(null, 0);
        options?.onExpressionChange?.("", 0);
      } else if (target.setExpression(line.expressionId, effectiveWeight)) {
        appliedExpr = true;
        this.lineAppliedExpression = shouldResetExpr;
        options?.onExpressionChange?.(line.expressionId, effectiveWeight);
      }
    }

    const wav = line.wav ?? line.bytes ?? null;
    let audioStarted = false;
    if (wav && wav.byteLength > 0) {
      try {
        if (options?.playAudio === false) {
          await target.lipSync(wav);
        } else {
          await target.speak(wav);
        }
        audioStarted = true;
      } catch {
        // Continue subtitle & expression lifecycle if audio output is unavailable.
      }
    }
    if (myRun !== this.runSeq) return;

    const charCount = codePointEndOffsets(line.text).length - 1;
    const inferredMs = wav ? wavDurationMs(wav) : null;
    const durationMs = Math.max(
      200,
      line.durationMs ?? inferredMs ?? Math.max(800, charCount * SUBTITLE_CHAR_MS),
    );

    this.showSubtitle(line.text, {
      speaker: line.speaker ?? this.defaultSpeaker,
      mood: line.mood,
      durationMs,
      holdMs: line.holdMs ?? SUBTITLE_DEFAULT_HOLD_MS,
    });

    const finishLine = () => {
      if (myRun !== this.runSeq) return;
      this.clearSpeechPoll();
      this.playing.set(false);
      this.activeTarget = null;
      this.activeOnExpressionChange = null;
      this.lineAppliedExpression = false;
      if (appliedExpr && shouldResetExpr) {
        try {
          target.setExpression(null, 0);
        } catch {
          // Target may already have been disposed.
        }
        options?.onExpressionChange?.("", 0);
      }
      options?.onComplete?.();
    };

    if (audioStarted && typeof target.speaking === "boolean") {
      if (!target.speaking) {
        finishLine();
        return;
      }
      const watchdog = this.scheduleTimer(finishLine, durationMs + SPEECH_WATCHDOG_SLACK_MS);
      this.speechPollInterval = setInterval(() => {
        if (myRun !== this.runSeq) {
          this.clearSpeechPoll();
          return;
        }
        let stillSpeaking = false;
        try {
          stillSpeaking = Boolean(target.speaking);
        } catch {
          stillSpeaking = false;
        }
        if (!stillSpeaking) {
          clearTimeout(watchdog);
          this.timers.delete(watchdog);
          finishLine();
        }
      }, SPEECH_POLL_MS);
    } else {
      this.scheduleTimer(finishLine, durationMs);
    }
  }

  /**
   * Executes a choreographed performance on `target` (either 2.5D `Player` or 3D `VrmBody`),
   * coordinating voice audio/lip-sync, expressions, short actions, gaze, particles, reactions,
   * and animated subtitles.
   *
   * Resolves once voice audio is loaded/started and all cues are scheduled (not when the
   * performance completes; use `options.onComplete` or observe `playing()` for natural completion).
   */
  async playScript(
    target: AvatarDirectorTarget,
    script: PerformanceScript,
    options?: RunPerformanceOptions,
  ): Promise<void> {
    this.stop({ keepEffect: true });
    const myRun = ++this.runSeq;
    this.activeTarget = target;
    this.activeOnExpressionChange = options?.onExpressionChange ?? null;
    this.activeScriptId.set(script.id);
    this.playing.set(true);

    target.clearMouth();
    target.setAway(false);
    options?.onAwayChange?.(false);

    this.setEffect(script.effect, script.effectIntensity ?? 1.0);

    // Resolve voice audio before launching cues so lip-sync and subtitles start tightly aligned.
    let wav: Uint8Array | null = null;
    if (script.voiceId && options?.resolveVoice) {
      try {
        wav = await options.resolveVoice(script.voiceId);
      } catch {
        wav = null;
      }
    }
    if (myRun !== this.runSeq) return;

    if (wav) {
      try {
        if (options?.playAudio === false) {
          await target.lipSync(wav);
        } else {
          await target.speak(wav);
        }
      } catch {
        // Continue visual choreography even if audio device is unavailable (e.g., headless tests).
      }
    }
    if (myRun !== this.runSeq) return;

    const speaker = script.speaker ?? this.defaultSpeaker;
    this.showSubtitle(script.line, {
      speaker,
      mood: script.mood,
      durationMs: script.durationMs,
      holdMs: SCRIPT_SUBTITLE_HOLD_MS,
    });

    const runCue = (cue: PerformanceCue) => {
      if (myRun !== this.runSeq) return;
      if (cue.expression) {
        const w = cue.expression.weight ?? 1.0;
        if (target.setExpression(cue.expression.id, w)) {
          options?.onExpressionChange?.(cue.expression.id ?? "", w);
        }
      }
      if (cue.action) {
        target.act(cue.action.id, cue.action.strength ?? 1.0);
      }
      if (cue.gaze) {
        target.lookAt(cue.gaze.x, cue.gaze.y);
      }
      if (cue.blink) {
        target.blink();
      }
      if (typeof cue.away === "boolean") {
        target.setAway(cue.away);
        options?.onAwayChange?.(cue.away);
      }
      if (cue.effect) {
        this.setEffect(cue.effect, cue.effectIntensity);
      }
      if (cue.reaction) {
        this.popReaction(cue.reaction);
      }
      if (cue.motion !== undefined) {
        target.setMotion?.(cue.motion);
      }
      if (cue.subtitle) {
        this.showSubtitle(cue.subtitle, {
          speaker,
          mood: script.mood,
          durationMs: Math.max(1200, script.durationMs - cue.atMs),
        });
      }
    };

    for (const cue of script.cues) {
      if (cue.atMs <= 0) {
        runCue(cue);
      } else {
        this.scheduleTimer(() => runCue(cue), cue.atMs);
      }
    }

    this.scheduleTimer(() => {
      if (myRun !== this.runSeq) return;
      this.playing.set(false);
      this.activeScriptId.set(null);
      this.activeTarget = null;
      this.activeOnExpressionChange = null;
      this.lineAppliedExpression = false;
      try {
        target.lookAt(null, 0);
        if (script.resetExpressionOnComplete !== false) {
          target.setExpression(null, 0);
        }
      } catch {
        // Target may already have been disposed.
      }
      if (script.resetExpressionOnComplete !== false) {
        options?.onExpressionChange?.("", 0);
      }
      options?.onComplete?.(script.id);
    }, script.durationMs + SCRIPT_TAIL_MS);
  }

  private scheduleTimer(fn: () => void, ms: number): ReturnType<typeof setTimeout> {
    const t = setTimeout(() => {
      this.timers.delete(t);
      fn();
    }, ms);
    this.timers.add(t);
    return t;
  }

  private clearSubtitleTimers() {
    if (this.subtitleInterval !== null) {
      clearInterval(this.subtitleInterval);
      this.subtitleInterval = null;
    }
    if (this.subtitleHoldTimer !== null) {
      clearTimeout(this.subtitleHoldTimer);
      this.subtitleHoldTimer = null;
    }
  }

  private clearSpeechPoll() {
    if (this.speechPollInterval !== null) {
      clearInterval(this.speechPollInterval);
      this.speechPollInterval = null;
    }
  }

  private resetSubtitleSignals() {
    this.subtitleMeta.set(null);
    this.subtitleText.set("");
    this.subtitleSpeaking.set(false);
    this.subtitleProgressPct.set(0);
    this.subtitle.set(null);
  }
}
