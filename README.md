


# livliv-nsh

[English](README.en.md) | [日本語](README.ja.md) | 简体中文

![livliv-nsh — 原生 2.5D & 3D 虚拟形象引擎、舞台编排与悬浮桌宠](assets/card_intro.png)


[LivLiv](https://github.com/livliv-dev/player) 2.5D 角色与 VRM 3D 虚拟形象播放器的 **[Native Shell (NSH)](https://github.com/longbridge/nsh)** 实现与可复用 `nshm` 扩展模块（还有一个演示应用）。模型解析、物理模拟与 wgpu 渲染全部运行在 Rust 侧独立渲染线程中，每帧零数据经过 QuickJS。

仓库内置完整的 **LivLiv Studio** 演示应用与开箱即用的演示素材（2.5D 角色 `Kujira`、3D VRM 1.0 角色 `Sendagaya Shino`、2 段 `.vrma` 全身动作与 6 段中文表现力语音；各素材的元数据与单独许可条款详见 [assets/CREDITS.md](assets/CREDITS.md)）。

https://github.com/user-attachments/assets/707ab437-ca50-4843-9334-ef9fe17f3593

## 关键能力概览

- **2.5D LivLiv 模型**：支持 `livliv-model` v4（自动降级兼容 v3 `livemaker-puppet`）、`.livliv` ZIP（自动剥离顶层单目录）与解包目录；网格形变、头发与软部件（`cheek` / `ear` / `mass`）弹簧、全身取景（`frame` / `whole` / `knee`）与 `setView`、眼白离屏遮罩、口型帧、多语言本地化表情标签与触摸反应。
- **3D VRM 与 `.vrma` 动作系统**：支持 VRM 0.x / 1.0（MToon / PBR Standard / Unlit、描边、透明排序、骨骼蒙皮 + 任意数量 Morph Target、O(N) SpringBone 物理）、内置 6 种全身动作与多片段 `.vrma` 动作库/编排队列、3D 轨道相机与构图预设（`bust` / `full` / `face`）。
- **语音口型与端侧面部追踪**：支持 WAV 解码、原采样率 `cpal` 播放（`audio` feature）与 24 kHz DSP 口型包络/元音分析（`speak`、静音 `lipSync`、外部 `setMouth`）；可选启用 macOS `AVFoundation` + Apple `Vision` 本地摄像头面部追踪（`camera` feature），并在后台线程非阻塞释放设备。
- **舞台编排与悬浮桌宠**：`StageDirector` 提供统一接口驱动 2.5D/3D 角色的单句演出（`playLine`）与多节点剧本（`playScript`），配合 WGSL GPU 粒子特效（`sakura` / `snow` / `maple` / `confetti` / `hearts` / `sparkles`）、浮动反应徽章、打字机台词与支持智能点击穿透 + `Cmd`/`Ctrl` 拖动的透明悬浮桌宠窗口。

## 快速运行

### 环境要求

- **macOS**（Apple Silicon / Metal；`nsh test --target macos`、悬浮桌宠点击穿透与可选 `camera` 面部追踪均面向 macOS）
- **Rust 工具链**（Rust 1.85+ / Edition 2024）
- **[Native Shell (`nsh`)](https://github.com/longbridge/nsh) CLI**（已加入 `PATH`）

```sh
nsh run                                          # 启动 LivLiv Studio 交互演示（支持 TSX 热重载）
nsh check                                        # Rust 检查 + 生成 .nsh/types/livliv-nsh-native.d.ts + TS 类型检查
nsh build                                        # QuickJS 打包 + 静态 Tailwind / token 检查
nsh test                                         # Rust 单元测试 / VRM 合成测试 + 无头 TSX 测试（全程静音）
nsh test --target macos                          # 在真实 macOS AppKit + Metal 窗口中运行并验证
cargo test --manifest-path ext/livliv-nsh-native/Cargo.toml --features camera -- camera
```

### 常见问题排查

- **离线构建（`CARGO_NET_OFFLINE=true`）**：在存在本地证书校验或离线缓存限制的环境中（依赖已缓存后），可在上述 `nsh check` / `nsh build` / `nsh test` / `cargo test` 命令前附加 `CARGO_NET_OFFLINE=true`，避免访问 crates.io 触发 TLS 证书校验失败。
- **macOS 编译警告**：构建脚本阶段可能出现 rustup `rust-objcopy` 的 `libLLVM.dylib` 提示，运行期开发宿主可能输出 `warn macos: Tokens(...)`，均属无害环境提示。
- **修改 Rust 或 `nsh.json` 后需重启 `nsh run`**：仅修改 TSX 支持热重载；变更 Rust 导出或 `capabilities` 需重启宿主进程。
- **透明悬浮窗点击穿透**：使用 `pointerEvents: "box-none"` / `"none"` 时，宿主 `nsh.json` 必须声明 `"windows": { "overlay": true }`（仅写 `"windows": true` 会静默剥离穿透属性）。

## 在其他 NSH 应用中作为 `nshm` 接入

### 1. 配置 `nsh.json` 依赖与 Cargo Features

在宿主应用的 `nsh.json` 中引入 `ext/livliv-nsh-native`：

```json
{
  "dependencies": {
    "livliv-nsh-native": {
      "path": "../livliv-nsh/ext/livliv-nsh-native"
    }
  }
}
```

可用 Cargo features（定义见 [ext/livliv-nsh-native/Cargo.toml](ext/livliv-nsh-native/Cargo.toml)）：
- **`audio`（默认开启）**：启用 `cpal` 本地音频输出以支持 `speak(wavBytes)`。
- **`camera`（可选）**：启用 macOS `AVFoundation` + Apple `Vision` 本地摄像头面部追踪，并自动向打包元数据添加 `NSCameraUsageDescription`：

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

> **自有音频播放器接入提示**：若宿主应用自行播放 TTS 或音频，可关闭默认 `audio` feature（或仅调用 `lipSync(wavBytes)` 而非 `speak()`），在不占用本地音频输出设备的情况下驱动口型同步，并配合 `Player` / `VrmBody` 与 `LivLivView` / `VrmAvatarView` 统一管理 2.5D 与 3D 形象。

### 2. 在 TSX 中加载资源并渲染

打包进应用的资产推荐使用 `?url` 导入，并通过 `fetch(url)` → `arrayBuffer()` 取得字节后加载（2.5D `.livliv` 用 `player.loadZip(bytes)`，3D `.vrm` 用 `vrmBody.loadFiles([{ path, bytes }])`，`.vrma` 用 `vrmBody.addVrma(bytes)`，`.wav` 传给 `director.playLine`）；无需声明 `capabilities.fs.read`，在无头测试、`nsh run` 与发布包中行为一致：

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
      text: "嗨！今天也一起元气满满地出发吧！",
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

如需加载用户磁盘上的 `.livliv` 或 `.vrm` 文件，可在声明 `capabilities.fs.read` 后调用 `player.loadFile(path)` / `player.loadDir(dir)` 或 `vrmBody.loadFile(path)`，并使用 `<VrmAvatarView body={vrmBody} revision={rev()} />` 渲染。完整接口说明见 [API.md](API.md)。

## 文档导航

- [API.md](API.md) — `livliv-nsh-native`、`/views`、`/stage` 完整 API 参考与 VRMA 动作指南
- [ARCHITECTURE.md](ARCHITECTURE.md) — 句柄注册、多视图帧步进、2.5D/VRM/音频/摄像头管线与 `.livliv` 包格式规范
- [CHANGELOG.md](CHANGELOG.md) — 版本与近期重要变更记录
- [AGENTS.md](AGENTS.md) — 开发者/Agent 核心不变量与避坑手册
- [assets/CREDITS.md](assets/CREDITS.md) — 内置演示素材清单与素材许可（**仅适用于 `assets/` 素材，不适用于源代码**）

## 目录结构

<details>
<summary>展开完整仓库文件结构</summary>

```text
App.tsx                              LivLiv Studio 演示应用入口（窗口与快捷键装配）
App.test.tsx                         无头 & --target macos 真机窗口测试
nsh.json                             演示宿主清单（capabilities.windows.overlay、camera feature）
theme.json                           Light / Dark 语义化主题 token
README.md / README.en.md / README.ja.md / API.md / ARCHITECTURE.md / CHANGELOG.md / AGENTS.md / LICENSE
assets/                              （已跟踪的内置演示素材，其余本地测试素材已 gitignore）
├── card_intro.png                   README 封面介绍图
├── p01.livliv                       内置 2.5D 角色 Kujira（livliv-model v4）
├── vrm/sendagaya_shino.vrm          内置 3D 角色 Sendagaya Shino（VRM 1.0）
├── vrma/                            demo_greeting.vrma / demo_groove.vrma（CC0）
├── voices/kujira_*.wav              6 段中文表现力语音（48 kHz PCM WAV）
└── CREDITS.md                       内置素材来源与许可说明
src/                                 LivLiv Studio 应用源码
├── avatar/                          模型状态、加载运行时、控制逻辑与 VRM 动作编排
│   ├── state.ts / runtime.ts / controls.ts / vrmMotion.ts
├── pet/                             悬浮桌宠控制器与智能穿透窗口
│   ├── petController.ts / PetWindow.tsx
├── studio/                          标题栏、主舞台与右侧检视器面板
│   ├── TitleBar.tsx / StagePanel.tsx
│   └── inspector/{ShowTab,FaceTab,VoiceTab,RigTab,VrmMotionPanel}.tsx
├── ui/                              基于 nsh/base 的语义化控件层（Controls.tsx / Icon.tsx）
├── kujiraPerformances.ts            6 组预定义舞台表演脚本与语音映射
└── telemetry.ts                     帧率与性能遥测轮询
tests/helpers/minimalVrma.ts         测试用最小 `.vrma` GLB 构造器
ext/livliv-nsh-native/               可复用 Rust + TSX `nshm` 扩展包（v0.2.0）
├── Cargo.toml                       features: default=["audio"], 可选 "camera"
├── build.rs                         启用 camera feature 时在 macOS 上链接 Vision.framework
├── nsh.json                         导出 `livliv-nsh-native/views` 与 `livliv-nsh-native/stage`
├── tsx/
│   ├── views.tsx                    LivLivView、VrmAvatarView、PuppetGpuView、VrmGpuView
│   ├── stage.tsx                    `livliv-nsh-native/stage` 统一入口导出
│   └── stage/                       director.ts / overlay.tsx / particles.wgsl.ts / glyphs.ts / director.test.ts
├── src/
│   ├── lib.rs                       NSH 原生模块、LivLive / Player / VrmBody 绑定与 GPU 渲染器注册
│   ├── load.rs / zip.rs / model.rs / pixels.rs   2.5D 包解包、v3/v4 清单校验与图像解码
│   ├── weights.rs / lattice.rs / keyforms.rs / fullbody.rs   2.5D 网格权重、晶格与全身取景
│   ├── sim.rs / idle.rs / actions.rs / params.rs / deform.rs / state.rs / gpu.rs   2.5D 模拟与 wgpu 渲染
│   ├── parts/{mod,read,field,spring,reaction}.rs 2.5D 软部件（cheek / ear / mass）物理与触摸反应
│   ├── glb.rs / vrm.rs / vrm_mesh.rs / vrm_material.rs / vrm_meta.rs   VRM 0.x/1.0 加载与资源数据模型
│   ├── vrm_vrma.rs / vrm_motions.rs / vrm_anim.rs   `.vrma` 解析、内置全身动作与编排队列
│   ├── vrm_pose.rs / vrm_spring.rs / vrm_body.rs   VRM 姿态求值、O(N) SpringBone 与多视图步进
│   ├── vrm_view.rs / vrm_draw.rs / vrm_gpu.rs / vrm_dfg.rs / vrm_wgsl.rs   VRM wgpu 共享管线与渲染
│   ├── voice.rs / dsp.rs            WAV 解码、原采样率 cpal 播放、24 kHz 口型包络/元音分析
│   └── camera.rs / track.rs / filters.rs / math3.rs   macOS AVFoundation + Vision 面部追踪与平滑
└── tests/golden/                    VRM 0.x/1.0 合成渲染与元数据测试 fixtures
```

</details>

## 许可说明

- **源代码**：本仓库源代码采用 **MIT License**，详见 [LICENSE](LICENSE)。
- **内置演示素材**：[assets/CREDITS.md](assets/CREDITS.md) 仅涵盖 `assets/` 下的内置演示模型、动作与语音素材的独立许可条款（例如 `assets/p01.livliv` 采用 CC BY-NC-SA 4.0，`assets/vrm/sendagaya_shino.vrm` 采用 VRM 1.0 License，`assets/vrma/` 采用 CC0 1.0），不适用于源代码。
