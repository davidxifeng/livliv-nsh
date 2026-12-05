# livliv-nsh

English | [日本語](README.ja.md) | [简体中文](README.md)

![livliv-nsh — Native 2.5D & 3D Avatar Engine, Stage Director & Desktop Pet](assets/card_intro.png)

A **[Native Shell (NSH)](https://github.com/longbridge/nsh)** implementation and reusable `nshm` extension package (with a showcase app) for **[LivLiv](https://github.com/livliv-dev/player) 2.5D** puppets and **VRM 3D** avatars. Model parsing, physics simulation, and wgpu rendering all run on dedicated Rust render threads, with **zero per-frame data crossing the QuickJS boundary**.

The repository ships the complete **LivLiv Studio** showcase app alongside ready-to-use bundled demo assets (2.5D character `Kujira`, 3D VRM 1.0 character `Sendagaya Shino`, 2 `.vrma` full-body motions, and 6 expressive Chinese voice clips; see [assets/CREDITS.md](assets/CREDITS.md) for metadata and per-asset license terms).

<https://github.com/user-attachments/assets/707ab437-ca50-4843-9334-ef9fe17f3593>

## Key Capabilities

- **2.5D LivLiv puppets**: Supports `livliv-model` v4 (auto-falling back to v3 `livemaker-puppet`), `.livliv` ZIP archives (auto-stripping a single top-level directory), and unpacked directories; mesh deformation, hair & soft-part (`cheek` / `ear` / `mass`) springs, full-body framing (`frame` / `whole` / `knee`) with `setView`, offscreen eye-white masking, mouth frames, localized expression labels, and touch reactions.
- **3D VRM & `.vrma` motion system**: Supports VRM 0.x / 1.0 (MToon / PBR Standard / Unlit, outlines, transparent sorting, skeletal skinning + arbitrary Morph Target counts, O(N) SpringBone physics), 6 built-in full-body motions plus a multi-clip `.vrma` library & sequence queue, and a 3D orbit camera with framing presets (`bust` / `full` / `face`).
- **Audio lip-sync & on-device face tracking**: WAV decoding with native-sample-rate `cpal` playback (`audio` feature) and 24 kHz DSP envelope/vowel lip-sync (`speak`, silent `lipSync`, external `setMouth`); optional macOS `AVFoundation` + Apple `Vision` camera face tracking (`camera` feature) with non-blocking background teardown.
- **Stage direction & floating desktop pet**: `StageDirector` provides a unified API to drive single-line (`playLine`) and multi-cue (`playScript`) performances for both 2.5D and 3D avatars, paired with WGSL GPU particle effects (`sakura`, `snow`, `maple`, `confetti`, `hearts`, `sparkles`), floating reaction badges, typewriter subtitles, and a transparent floating desktop-pet window with smart click-through and `Cmd`/`Ctrl` native dragging.

## Quick Start

### Prerequisites

- **macOS** (Apple Silicon / Metal; `nsh test --target macos`, desktop-pet click-through, and optional `camera` face tracking target macOS)
- **Rust toolchain** (Rust 1.85+ / Edition 2024)
- **[Native Shell (`nsh`)](https://github.com/longbridge/nsh) CLI** available on `PATH`

```sh
nsh run                                          # Launch the LivLiv Studio interactive demo (TSX hot reload)
nsh check                                        # Rust check + regenerate .nsh/types/livliv-nsh-native.d.ts + TS typecheck
nsh build                                        # QuickJS bundle + static Tailwind / token lint
nsh test                                         # Rust unit / VRM synthetic tests + headless TSX tests (fully silent)
nsh test --target macos                          # Run and verify in real macOS AppKit + Metal windows
cargo test --manifest-path ext/livliv-nsh-native/Cargo.toml --features camera -- camera
```

### Troubleshooting

- **Offline builds (`CARGO_NET_OFFLINE=true`)**: In environments with local certificate or offline-cache restrictions (once dependencies are cached), prefix `nsh check` / `nsh build` / `nsh test` / `cargo test` with `CARGO_NET_OFFLINE=true` to avoid crates.io TLS certificate verification failures.
- **macOS build warnings**: The `libLLVM.dylib` note from rustup's `rust-objcopy` during build scripts and `warn macos: Tokens(...)` from the dev host are harmless.
- **Restart `nsh run` after Rust or `nsh.json` changes**: Only TSX edits hot-reload; changes to Rust exports or `capabilities` require restarting the host process.
- **Transparent overlay click-through**: When using `pointerEvents: "box-none"` or `"none"`, the host `nsh.json` must declare `"windows": { "overlay": true }` (plain `"windows": true` silently strips click-through properties).

## Integrating as an `nshm` Package

### 1. Configure `nsh.json` and Cargo Features

Add `ext/livliv-nsh-native` to your host app's `nsh.json`:

```json
{
  "dependencies": {
    "livliv-nsh-native": {
      "path": "../livliv-nsh/ext/livliv-nsh-native"
    }
  }
}
```

Available Cargo features (defined in [ext/livliv-nsh-native/Cargo.toml](ext/livliv-nsh-native/Cargo.toml)):

- **`audio` (enabled by default)**: Enables local `cpal` audio output for `speak(wavBytes)`.
- **`camera` (optional)**: Enables macOS `AVFoundation` + Apple `Vision` on-device camera face tracking and automatically injects `NSCameraUsageDescription` into packaged metadata:

```json
{
  "dependencies": {
    "livliv-nsh-native": {
      "path": "../livliv-nsh/ext/livliv-nsh-native",
      "features": ["camera"]
    }
  }
}
```

> **Bringing your own audio player**: If your host app plays TTS or audio itself, disable the default `audio` feature (or call `lipSync(wavBytes)` instead of `speak()`) to drive lip-sync without claiming the local audio output device, while managing both 2.5D and 3D avatars uniformly through `Player` / `VrmBody` and `LivLivView` / `VrmAvatarView`.

### 2. Load Assets and Render in TSX

For bundled assets, use `?url` imports and `fetch(url)` → `arrayBuffer()` (`player.loadZip(bytes)` for 2.5D `.livliv`, `vrmBody.loadFiles([{ path, bytes }])` for 3D `.vrm`, `vrmBody.addVrma(bytes)` for `.vrma`, and `director.playLine` for `.wav`). This requires no `capabilities.fs.read` and behaves identically across headless tests, `nsh run`, and release bundles:

```tsx
import { cleanup, mount, signal, View } from "nsh";
import { Window } from "nsh/desktop";
import { Player } from "livliv-nsh-native";
import { LivLivView } from "livliv-nsh-native/views";
import { AvatarStageOverlay, StageDirector } from "livliv-nsh-native/stage";
import kujiraUrl from "./assets/p01.livliv?url";
import helloWavUrl from "./assets/voices/kujira_greeting.wav?url";

function AvatarStage() {
  const player = new Player();
  const director = new StageDirector({ defaultSpeaker: "Kujira" });
  const rev = signal(0);

  cleanup(() => {
    director.stop();
    player.dispose();
  });

  void (async () => {
    const modelBytes = new Uint8Array(await (await fetch(kujiraUrl)).arrayBuffer());
    await player.loadZip(modelBytes);
    rev.set(rev() + 1);

    const wavBytes = new Uint8Array(await (await fetch(helloWavUrl)).arrayBuffer());
    await director.playLine(player, {
      text: "嗨！今天也一起元气满满地出发吧！", // matches the bundled Chinese voice clip
      wav: wavBytes,
      expressionId: "smile",
      effect: "sakura",
    });
  })();

  return (
    <View class="relative flex-1 bg-background">
      <LivLivView player={player} revision={rev()} class="flex-1" />
      <AvatarStageOverlay director={director} />
    </View>
  );
}

mount(() => (
  <Window id="main" title="Avatar Demo" defaultSize={{ width: 640, height: 800 }}>
    {AvatarStage}
  </Window>
));
```

To load `.livliv` or `.vrm` files from the user's disk, declare `capabilities.fs.read` and call `player.loadFile(path)` / `player.loadDir(dir)` or `vrmBody.loadFile(path)`, then render with `<VrmAvatarView body={vrmBody} revision={rev()} />`. See [API.md](API.md) for the complete API reference.

## Documentation

- [API.md](API.md) — Complete API reference for `livliv-nsh-native`, `/views`, `/stage`, and the VRMA motion guide
- [ARCHITECTURE.md](ARCHITECTURE.md) — Handle registry, multi-view frame stepping, 2.5D/VRM/audio/camera pipelines, and the `.livliv` package spec
- [CHANGELOG.md](CHANGELOG.md) — Release history and notable recent changes
- [AGENTS.md](AGENTS.md) — Core invariants and common pitfalls for developers and agents
- [assets/CREDITS.md](assets/CREDITS.md) — Bundled demo asset manifest and licenses (**applies to `assets/` only, not source code**)

## Repository Layout

<details>
<summary>Expand full repository tree</summary>

```text
App.tsx                              LivLiv Studio showcase app entry (window & shortcut assembly)
App.test.tsx                         Headless & --target macos real-window tests
nsh.json                             Showcase host manifest (capabilities.windows.overlay, camera feature)
theme.json                           Light / Dark semantic theme tokens
README.md / README.en.md / README.ja.md / API.md / ARCHITECTURE.md / CHANGELOG.md / AGENTS.md / LICENSE
assets/                              (tracked bundled demo assets; other local test assets are gitignored)
├── card_intro.png                   README hero banner card
├── p01.livliv                       Bundled 2.5D character Kujira (livliv-model v4)
├── vrm/sendagaya_shino.vrm          Bundled 3D character Sendagaya Shino (VRM 1.0)
├── vrma/                            demo_greeting.vrma / demo_groove.vrma (CC0)
├── voices/kujira_*.wav              6 expressive Chinese voice clips (48 kHz PCM WAV)
└── CREDITS.md                       Bundled asset sources and license notes
src/                                 LivLiv Studio app source
├── avatar/                          Model state, loading runtime, controls, VRM motion orchestration
│   ├── state.ts / runtime.ts / controls.ts / vrmMotion.ts
├── pet/                             Floating desktop-pet controller and smart click-through window
│   ├── petController.ts / PetWindow.tsx
├── studio/                          Title bar, main stage, and right-side inspector panels
│   ├── TitleBar.tsx / StagePanel.tsx
│   └── inspector/{ShowTab,FaceTab,VoiceTab,RigTab,VrmMotionPanel}.tsx
├── ui/                              Semantic control layer on nsh/base (Controls.tsx / Icon.tsx)
├── kujiraPerformances.ts            6 predefined stage performance scripts and voice mappings
└── telemetry.ts                     FPS & performance telemetry polling
tests/helpers/minimalVrma.ts         Minimal `.vrma` GLB builder for tests
ext/livliv-nsh-native/               Reusable Rust + TSX `nshm` extension package (v0.2.0)
├── Cargo.toml                       features: default=["audio"], optional "camera"
├── build.rs                         Links Vision.framework on macOS when the camera feature is enabled
├── nsh.json                         Exports `livliv-nsh-native/views` and `livliv-nsh-native/stage`
├── tsx/
│   ├── views.tsx                    LivLivView, VrmAvatarView, PuppetGpuView, VrmGpuView
│   ├── stage.tsx                    Unified `livliv-nsh-native/stage` entry exports
│   └── stage/                       director.ts / overlay.tsx / particles.wgsl.ts / glyphs.ts / director.test.ts
├── src/
│   ├── lib.rs                       NSH native module, LivLive / Player / VrmBody bindings, GPU renderer registration
│   ├── load.rs / zip.rs / model.rs / pixels.rs   2.5D package unpacking, v3/v4 manifest validation, image decoding
│   ├── weights.rs / lattice.rs / keyforms.rs / fullbody.rs   2.5D mesh weights, lattice, full-body framing
│   ├── sim.rs / idle.rs / actions.rs / params.rs / deform.rs / state.rs / gpu.rs   2.5D simulation & wgpu rendering
│   ├── parts/{mod,read,field,spring,reaction}.rs 2.5D soft-part (cheek / ear / mass) physics & touch reactions
│   ├── glb.rs / vrm.rs / vrm_mesh.rs / vrm_material.rs / vrm_meta.rs   VRM 0.x/1.0 loading and asset data model
│   ├── vrm_vrma.rs / vrm_motions.rs / vrm_anim.rs   `.vrma` parsing, built-in full-body motions, queue orchestration
│   ├── vrm_pose.rs / vrm_spring.rs / vrm_body.rs   VRM pose evaluation, O(N) SpringBone, multi-view stepping
│   ├── vrm_view.rs / vrm_draw.rs / vrm_gpu.rs / vrm_dfg.rs / vrm_wgsl.rs   VRM wgpu shared pipelines & rendering
│   ├── voice.rs / dsp.rs            WAV decoding, native-sample-rate cpal playback, 24 kHz lip-sync envelope/vowel analysis
│   └── camera.rs / track.rs / filters.rs / math3.rs   macOS AVFoundation + Vision face tracking and smoothing
└── tests/golden/                    VRM 0.x/1.0 synthetic rendering & metadata test fixtures
```

</details>

## License

- **Source code**: This repository's source code is licensed under the **MIT License**; see [LICENSE](LICENSE).
- **Bundled demo assets**: [assets/CREDITS.md](assets/CREDITS.md) covers only the separate license terms of the bundled models, motions, and voice assets under `assets/` (e.g., `assets/p01.livliv` is CC BY-NC-SA 4.0, `assets/vrm/sendagaya_shino.vrm` is under the VRM 1.0 License, and `assets/vrma/` is CC0 1.0) and does not apply to source code.
