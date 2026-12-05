# API 参考

`livliv-nsh-native` 对 TSX 暴露三个入口：

```tsx
import { LivLive, Player, VrmBody } from "livliv-nsh-native";
import { LivLivView, VrmAvatarView, PuppetGpuView, VrmGpuView } from "livliv-nsh-native/views";
import {
  StageDirector,
  AvatarStageOverlay,
  StageEffectsLayer,
  wavDurationMs,
  STAGE_EFFECT_MODES,
  STAGE_PARTICLE_SHADER_WGSL,
} from "livliv-nsh-native/stage";
```

- **原生模块（`livliv-nsh-native`）**：导出辅助对象 `LivLive`、2.5D 角色类 `Player` 与 3D 角色类 `VrmBody`。其 TypeScript 声明由 `nsh check` 从 Rust 源码自动生成到 `.nsh/types/livliv-nsh-native.d.ts`（不要手动编辑该文件）。
- **子路径导出（`ext/livliv-nsh-native/nsh.json`）**：导出 `livliv-nsh-native/views` 与 `livliv-nsh-native/stage`。两个底层原生 GPU view（`livliv-nsh-native/puppet`、`livliv-nsh-native/vrm`）通过 `livliv-nsh-native/views` 中的 `PuppetGpuView` / `VrmGpuView`（props: `{ handle, revision }`）或高层交互组件 `LivLivView` / `VrmAvatarView` 挂载。

---

## 核心约定

- **状态常驻 Rust 侧**：`Player` 与 `VrmBody` 是轻量句柄（通过 `id` 索引），状态在 Rust 侧维护并由各视图渲染线程按 `handle` 读取，每帧零数据经过 QuickJS。
- **`revision`**：切换模型、调整构图预设或暂停态修改参数时递增 `revision`，以触发非动画态 GPU view 重绘。
- **`animating()`**：当 `playing` 为 `true`（且 2.5D `Player` 已加载模型）时，GPU view 按显示刷新率连续绘制；暂停时仅在 prop 变化时绘制。
- **多视图共享与 4ms 步进去重**：单个 `Player` 或 `VrmBody` 可同时绑定到多个视图（如主舞台 + 悬浮桌宠）。两套引擎均在渲染步进中做了 4ms 同帧去重，同一 vsync 内只推进一次物理与动画。
- **沙箱合规**：`Player.loadDir` / `Player.loadFile` / `VrmBody.loadFile` / `VrmBody.addVrmaFile` 均经由 NSH `System::readable_file` 校验 `capabilities.fs.read`；目录加载禁止符号链接或 `..` 逃逸。打包内嵌资源优先使用 `?url` + `fetch()` + `loadZip()` / `loadFiles()` / `addVrma()`。
- **Cargo Features**：默认启用 `audio`（`cpal` 播放 WAV）；`camera`（macOS AVFoundation + Apple Vision 面部追踪与 `NSCameraUsageDescription`）为可选 feature。
- **释放资源**：调用 `dispose()`（或 `using` / `Symbol.dispose`）立即释放 Rust 侧状态、停止语音/摄像头并注销句柄；释放后再次调用任何方法会抛出异常。

---

## `LivLive` 模块

| 成员 | 说明 |
|---|---|
| `stats(handle: number): FrameStats` | 返回绑定到 `Player` 句柄的首个 GPU view 的渲染统计与视图数（无效句柄返回全 0；更推荐直接读 `player.stats`）。 |
| `vrmStats(handle: number): FrameStats` | 返回 `VrmBody` 句柄的渲染统计（frames、renderAvgMs、views；body id 与 player id 独立计数；更推荐直接读 `body.stats`）。 |
| `dragModifierDown(): boolean` | 全局是否按住 `Cmd`（macOS）或 `Ctrl` 键（macOS 通过 `CGEventSourceFlagsState` 查询，无需辅助功能权限），用于点击穿透桌宠的按键解锁拖动。 |

---

## `Player`（2.5D LivLiv 角色）

### 生命周期与加载

| 成员 | 说明 |
|---|---|
| `new Player()` | 创建一个尚未加载模型的 `Player`。 |
| `get id(): number` | 句柄编号，传给 `PuppetGpuView` 的 `handle` prop。 |
| `get stats(): FrameStats` | 当前绑定到此 `Player` 的首个 GPU view 的渲染统计。 |
| `loadDir(dir: string): Promise<ModelInfo>` | 从磁盘目录读取 `model.json` 与 `textures/`（受 `capabilities.fs.read` 校验）。 |
| `loadZip(bytes: Uint8Array): Promise<ModelInfo>` | 从 `.livliv` ZIP 字节加载（自动剥离顶层单目录前缀）。 |
| `loadFile(path: string): Promise<ModelInfo>` | 从磁盘路径读取 `.livliv` ZIP 包（受 `capabilities.fs.read` 校验）。 |
| `loadFiles(files: FileEntry[]): Promise<ModelInfo>` | 按包内路径与字节数组加载（自动定位最浅层的 `model.json`）。 |
| `dispose(): void` / `[Symbol.dispose](): void` | 立刻注销句柄并释放 Rust 状态、语音与摄像头。 |

### 播放、姿态、表情与动作

| 成员 | 说明 |
|---|---|
| `play(): void` / `pause(): void` / `get playing(): boolean` | 运行 / 暂停动画（暂停时保留上一帧画面）。 |
| `setIdle(on: boolean): void` / `get idle(): boolean` | 开关自动 idle（呼吸、眨眼、微晃、视线漫游，默认 `true`）。 |
| `get params(): ParamsOut` / `setParams(values: ParamsIn): void` | 读取当前合成姿态参数 / 设置持久化基础参数（与 idle 叠加，各字段自动钳位）。 |
| `get expressions(): string[]` | 已加载模型声明的表情 id 列表。 |
| `get expressionItems(): ExpressionItem[]` | 带本地化显示名（中文优先，次选英文）与可选快捷键（`"1"`..`"9"`）的表情元数据列表。 |
| `setExpression(id: string \| null, weight: number): boolean` | 平滑切换表情；`null` 回到中性。未加载模型或无此 id 返回 `false`。**注意**：2.5D 表情为整脸贴片，持续显示时请传 `1.0` 或 `0`，避免停在 `(0.3, 0.7)` 交叉淡入区间导致双眼重影。 |
| `act(id: string, strength: number): void` | 触发短动作：`"nod"`、`"shake"`、`"tilt"`、`"hop"`、`"shy"`（`strength` 范围 `0..1`）。 |
| `setAway(on: boolean): void` | 进入 / 退出打盹状态（闭眼、低头、慢呼吸）。建议在 `setAway(true)` 前先清空 2.5D 表情。 |
| `lookAt(x: number \| null, y: number): void` | 注视画布归一化坐标（`-1..1`，`y` 向上）；`null` 恢复自然视线。需 `idle` 开启。 |
| `blink(): void` | 立即眨眼一次（需 `idle` 开启）。 |
| `get tuning(): TuningOut` / `setTuning(changes: TuningIn): void` / `resetTuning(key: string): void` | 读取 / 修改（`0..10` 倍数）/ 重置单条物理与动作手感参数；非法键名或负值/NaN 将抛错且不修改状态。 |

### 取景与多视图坐标映射

| 成员 | 说明 |
|---|---|
| `setFit(fit: FitMode): void` / `get fit(): FitMode` | 全身模型取景模式：`"frame"`（半身框，默认）、`"whole"`（全身）、`"knee"`（膝上）。 |
| `setView(x: number, y: number, zoom: number, head: boolean): void` / `get view(): ViewConfig` | 设置画布平移（视图宽/高份额 `-2..2`，`y` 向上）、缩放（`0.25..4`）与头像特写裁剪（`head: true`）。 |
| `canvasToModel(x: number, y: number): number[]` | 按首个已渲染视图的尺寸把 CSS px 映射为模型像素 `[mx, my]`；尚未绘制过返回空数组。 |
| `canvasToModelIn(x: number, y: number, width: number, height: number): number[]` | 按指定视图的 CSS 宽高 `(width, height)` 精确映射为模型像素；多视图共享同一 `Player` 时应优先使用。 |
| `partRectsIn(width: number, height: number): PartHitRect[]` | 将可交互软部件（脸颊）投影为指定视图尺寸内的 CSS 命中矩形，供 `pointerEvents: "box-none"` 穿透桌宠局部挂载触摸热区。 |

### 软部件与触摸交互

| 成员 | 说明 |
|---|---|
| `get parts(): PartInfo[]` | 模型定义的软部件（`rig.parts`）：`id` 与 `kind`（`"cheek"` / `"ear"` / `"mass"`）。 |
| `get touching(): boolean` | 当前是否有指针按住在软部件上。 |
| `touchDown(x: number, y: number): boolean` | 在模型像素坐标按下，命中软部件返回 `true`。 |
| `touchMove(dx: number, dy: number): boolean` | 传入相对按下点的累计模型像素位移，返回是否处于按住状态。 |
| `touchUp(): boolean` / `touchCancel(): boolean` | 抬起 / 系统取消触摸。 |
| `get touchReaction(): TouchReaction` | 当前触摸反应编排配置。 |
| `get touchReactionShown(): TouchShown` | 当前最上层显示的触摸反应表情与权重（无反应时 `expression` 为空字符串）。 |

### 语音口型与摄像头面部追踪

| 成员 | 说明 |
|---|---|
| `speak(bytes: Uint8Array): Promise<void>` | 播放 16-bit PCM WAV 并驱动口型同步（未启用 `audio` feature 时自动降级为静音时钟同步）。 |
| `lipSync(bytes: Uint8Array): Promise<void>` | 仅按墙钟驱动 16-bit PCM WAV 口型同步，不打开音频输出设备（供宿主自行播放 TTS 时使用）。 |
| `stopSpeaking(): void` / `get speaking(): boolean` | 停止当前语音/口型同步 / 是否正在说话。 |
| `setMouth(open: number, vowel: number): void` / `clearMouth(): void` | 外部直接驱动口型（`open` `0..1`，`vowel` `-1..1`，-1 圆唇 o/u，+1 展唇 i/e）/ 释放外部覆盖。 |
| `startCamera(): Promise<void>` / `stopCamera(): void` / `get cameraOn(): boolean` | 开启 / 异步关闭 macOS 摄像头面部追踪（需启用 `camera` feature，关闭在后台线程执行不阻塞 JS）。 |
| `setTrackingMirror(mirror: boolean): void` | 设置摄像头镜像模式（默认镜像）。 |
| `calibrateTracking(): void` | 将当前捕捉到的人脸姿态标定为正面零位。 |
| `get trackingSeen(): boolean` | 摄像头当前是否检测到人脸。 |

---

## `VrmBody`（3D VRM 角色）

支持 VRM 0.x / 1.0（`.vrm` / `.glb`），提供与 `Player` 同构的自动 idle、短动作、表情缓动、视线注视、打盹、WAV/外部口型同步，以及完整的 `.vrma` 全身动作与 3D 轨道相机。载入失败时 Promise 拒绝，旧角色保持在画布上不受破坏。

### 生命周期、姿态、表情与语音

| 成员 | 说明 |
|---|---|
| `new VrmBody()` | 创建一个尚未加载模型的 `VrmBody`。 |
| `get id(): number` | 句柄编号，传给 `VrmGpuView` 的 `handle` prop。 |
| `get stats(): FrameStats` | 当前 `VrmBody` 的渲染帧统计（frames、renderAvgMs、views）。 |
| `loadFile(path: string): Promise<VrmInfo>` | 从磁盘路径读取 VRM 文件（受 `capabilities.fs.read` 校验）。 |
| `loadFiles(files: FileEntry[]): Promise<VrmInfo>` | 从内存字节数组加载 VRM（含其引用的包内资源）。 |
| `get expressions(): string[]` | 支持的表情 id 列表（加载后始终包含 `"smile"` 及模型声明的预设/自定义表情）。 |
| `setExpression(id: string \| null, weight: number): boolean` | 平滑切换表情（3D VRM 支持 `0..1` 任意连续权重）；`null` 回中性；未加载或无此 id 返回 `false`。 |
| `get params(): ParamsOut` / `setParams(values: ParamsIn): void` | 读取当前姿态参数 / 设置基础姿态参数。 |
| `setIdle(on: boolean): void` / `get idle(): boolean` | 开关自动 idle。 |
| `act(id: string, strength: number): void` | 短动作：`"nod"`、`"shake"`、`"tilt"`、`"hop"`、`"shy"`。 |
| `setAway(on: boolean): void` | 打盹 / 唤醒。 |
| `lookAt(x: number \| null, y: number): void` / `blink(): void` | 注视（`-1..1`，`y` 向上）/ 立即眨眼。 |
| `speak(bytes: Uint8Array): Promise<void>` / `lipSync(bytes: Uint8Array): Promise<void>` | WAV 语音口型同步（带声 / 静音墙钟模式）。 |
| `stopSpeaking(): void` / `get speaking(): boolean` | 停止说话 / 当前是否处于说话状态。 |
| `setMouth(open: number, vowel: number): void` / `clearMouth(): void` | 外部实时驱动 VRM 口型 Morph（`aa`/`ee`/`ih`/`ou`/`oh`）/ 释放覆盖。 |
| `play(): void` / `pause(): void` / `get playing(): boolean` | 运行 / 暂停动画。 |
| `dispose(): void` / `[Symbol.dispose](): void` | 立即释放 Rust 状态、停止语音与动作并清空 GPU 缓存。 |

### 全身动作、`.vrma` 动作库与相机

| 成员 | 说明 |
|---|---|
| `addVrma(bytes: Uint8Array, name?: string \| null, playNow?: boolean \| null): Promise<VrmMotionInfo>` | 从字节解析 `.vrma` 并加入多片段动作库；`playNow` 默认 `true`（传 `false` 仅入库不立即切换）。 |
| `addVrmaFile(path: string, playNow?: boolean \| null): Promise<VrmMotionInfo>` | 从磁盘路径加载 `.vrma` 加入动作库（受 `capabilities.fs.read` 校验）。 |
| `removeVrma(id: string): boolean` | 按 `id` 移除已加载的 `.vrma` 片段（同时清理其在编排队列中的步骤）。 |
| `get vrmas(): VrmMotionInfo[]` | 当前动作库中全部已加载的 `.vrma` 片段元数据。 |
| `setMotion(id?: string \| null): boolean` | 播放内置动作（`"idle"` / `"walk"` / `"wave"` / `"dance"` / `"jump"` / `"spin"`）、`"vrma"`（最近添加片段）或具体 `vrma:*` id / 显示名；传 `null` 平滑回退至站姿。 |
| `stopMotion(): void` | 停止当前动作与队列，经 0.25s 平滑过渡回站姿。 |
| `get motion(): string \| null` | 当前正在播放的动作 id，无动作时为 `null`。 |
| `playMotionSequence(steps: VrmMotionStepIn[], loopSequence?: boolean \| null): boolean` | 按帧同步编排并连续播放多段内置或 `.vrma` 动作序列；任意步骤 id 无法解析或列表为空时返回 `false`。 |
| `get motionState(): VrmMotionState` | 读取实时播放进度、总时长与序列当前索引/循环状态。 |
| `setMotionRootMode(mode: string): void` | 设置 `hips` 根位移相机处理模式：`"follow"`（默认）、`"in-place"`（兼容 `"inplace"`）、`"raw"`。 |
| `setMotionSpeed(speed: number): void` | 设置全局动作播放倍速（`0..4`，默认 `1.0`）。 |
| `setFit(mode: string): void` / `get fit(): string` | 切换构图预设：`"bust"`（半身，默认）、`"full"`（全身，兼容 `"whole"`）、`"face"`（特写，兼容 `"head"`）。 |
| `setCamera(yaw: number, pitch: number, zoom: number, yOffset?: number \| null): void` | 设置 3D 轨道相机：`yaw`（度，归一化到 `[-180, 180]`）、`pitch`（度，钳位 `[-60, 60]`）、`zoom`（`0.35..3.5`）、可选 `yOffset`（`-1..1`）。 |
| `resetCamera(): void` | 重置 3D 轨道相机至正面默认视角（`yaw=0, pitch=0, zoom=1, yOffset=0`）。 |

---

## 数据类型（`livliv-nsh-native`）

| 类型 | 定义 / 字段 |
|---|---|
| `FitMode` | `"frame" \| "whole" \| "knee"` |
| `FileEntry` | `{ path: string; bytes: Uint8Array }` |
| `ModelInfo` | `{ name, width, height, layers, fullBody, expressions: string[], expressionItems: ExpressionItem[] }` |
| `ExpressionItem` | `{ id, label, labels?: unknown \| null, hotkey?: string \| null }` |
| `ViewConfig` | `{ x, y, zoom, head }` |
| `FrameStats` | `{ frames, fps, avgMs, minMs, maxMs, p95Ms, renderAvgMs, renderMaxMs, width, height, scale, format, views, histogram: number[], model?: string \| null }` |
| `ParamsIn` / `ParamsOut` | `angleX`, `angleY`, `angleZ`, `eyeLOpen`, `eyeROpen`, `eyeBallX`, `eyeBallY`, `browLY`, `browRY`, `mouthOpen`, `smile`, `vowel`, `bodyX`, `bodyZ`, `breath`（`ParamsIn` 全部可选可空） |
| `TuningIn` / `TuningOut` | `turn`, `nod?`, `hair`, `blink`, `expr`, `mouth`, `breath`, `gaze`, `hairFront?`, `hairBack?`, `hairSway?`, `hairRest?`, `fringe?`, `parts?`, `partsEar?`, `partsCheek?`, `partsMass?`（`TuningIn` 全部可选可空） |
| `PartInfo` | `{ id: string; kind: string }` |
| `PartHitRect` | `{ id: string; kind: string; x: number; y: number; width: number; height: number }`（CSS 点） |
| `TouchReaction` | `{ expression, weight, tap, pool: string[], poke?: TouchPoke \| null, many?: TouchPoke \| null, hold?: TouchHold \| null, gap }` |
| `TouchPoke` / `TouchHold` / `TouchShown` | `{ expression, from }` / `{ expression, after }` / `{ expression, weight }` |
| `VrmInfo` | `{ name, expressions: BodyExpression[], meta?: VrmTerms \| null }` |
| `BodyExpression` | `{ id, label, labels?: unknown \| null }` |
| `VrmTerms` | `{ spec: "1" \| "0", author?: VrmAuthor \| null, license?: VrmLicense \| null, use?, commercial?, violence?, sexual?, redistribution?, modification?, raw }` |
| `VrmAuthor` / `VrmLicense` | `{ name: string }` / `{ id?: string \| null, url?: string \| null }` |
| `VrmMotionInfo` | `{ id, name, duration, tracks, hasHipsTranslation, hasLookAt, expressions: string[] }` |
| `VrmMotionStepIn` | `{ id, duration?: number \| null, repeat?: number \| null, blend?: number \| null, speed?: number \| null }` |
| `VrmMotionState` | `{ active?: string \| null, time, duration?: number \| null, sequenceIndex?: number \| null, sequenceLength, sequenceLoop }` |

---

## 视图组件（`livliv-nsh-native/views`）

| 导出 | Props / 行为说明 |
|---|---|
| `PuppetGpuView` | 底层 2.5D GPU view（绑定原生渲染器 `livliv-nsh-native/puppet`），props：`{ handle: number; revision: number }`。 |
| `VrmGpuView` | 底层 3D VRM GPU view（绑定原生渲染器 `livliv-nsh-native/vrm`），props：`{ handle: number; revision: number }`。 |
| `LivLivView` | 交互式 2.5D 角色视图，封装 `PuppetGpuView` 与基于 `onLayout` 的 per-view `canvasToModelIn` 软部件捏拉交互。<br/>Props（`LivLivViewProps`）：<br/>• `player: Player` — 要渲染的 `Player` 实例<br/>• `revision?: number` — 内容或取景变化时递增（默认 `0`）<br/>• `interactive?: boolean` — 是否启用软部件触摸/拖拽（默认 `true`）<br/>• `class?: string` — 容器 Tailwind 类名（默认 `"flex-1"`） |
| `VrmAvatarView` | 交互式 3D VRM 视图，封装 `VrmGpuView` 与拖拽轨道相机旋转。<br/>Props（`VrmAvatarViewProps`）：<br/>• `body: VrmBody` — 要渲染的 `VrmBody` 实例<br/>• `revision?: number` — 模型或相机变化时递增（默认 `0`）<br/>• `interactive?: boolean` — 是否启用画布拖拽旋转（默认 `true`）<br/>• `orbitState?: () => { yaw: number; pitch: number; zoom: number; yOffset?: number }` — 同步外部相机滑块状态<br/>• `onOrbitChange?: (yaw: number, pitch: number) => void` — 拖拽时回调最新角度（度）<br/>• `class?: string` — 容器 Tailwind 类名（默认 `"flex-1"`）<br/>**拖拽映射**：水平拖动 `yaw = (startYaw - dx * 0.5)` 并归一化到 `[-180°, 180°]`；垂直拖动 `pitch = clamp(startPitch + dy * 0.35, -60°, 60°)`。 |

---

## 舞台编排与 GPU 特效（`livliv-nsh-native/stage`）

适用于 `Player`（2.5D）与 `VrmBody`（3D）的响应式演出导演、WGSL 粒子层与台词/情绪气泡覆盖层（所有视觉层均固定 `pointerEvents: "none"`，不阻挡下方角色交互或桌宠穿透）。

### `StageDirector`

构造函数：`new StageDirector(options?: StageDirectorOptions)`（支持 `{ defaultSpeaker?: string }`，当单句或剧本省略 `speaker` 时用作默认说话人，不再硬编码角色名）。

#### 公共响应式 Signals

| Signal | 类型 | 说明 |
|---|---|---|
| `effect` | `StageEffectKind` | 当前粒子特效种类（默认 `"none"`） |
| `effectIntensity` | `number` | 粒子强度（`0.2..1.5`，默认 `1.0`） |
| `activeScriptId` | `string \| null` | 当前正在执行的 `PerformanceScript.id` |
| `playing` | `boolean` | 是否有单句或剧本正在播放 |
| `subtitle` | `SubtitleState \| null` | 聚合台词状态（兼容订阅者） |
| `subtitleMeta` | `SubtitleMeta \| null` | 细粒度台词静态元数据（`speaker`、`mood`、`fullText`） |
| `subtitleText` | `string` | 细粒度当前已逐字展开的可见文本 |
| `subtitleSpeaking` | `boolean` | 细粒度当前是否仍在说话时间窗内 |
| `subtitleProgressPct` | `number` | 细粒度进度百分比（`0..100`） |
| `reactions` | `readonly ReactionSpec[]` | 当前显示中的浮动情绪气泡（最多保留最近 4 条） |

#### 公共方法

| 方法 | 说明 |
|---|---|
| `setEffect(kind: StageEffectKind, intensity?: number)` | 立即切换背景 GPU 粒子特效与强度。 |
| `popReaction(spec: Omit<ReactionSpec, "id">)` | 在角色四周弹出一条情绪气泡，到期（默认 `2200ms`）后自动移除。 |
| `showSubtitle(text, opts?)` | 显示打字机台词卡片（`opts?: { speaker?, mood?, durationMs?, holdMs? }`）。 |
| `clearSubtitle()` | 立即清除当前台词与定时器。 |
| `stop(opts?: { keepEffect?: boolean; resetExpression?: boolean })` | 取消当前演出/单句、停止语音、恢复视线与 `away(false)`。`keepEffect: true` 保留当前粒子特效；当单句设置了表情且未显式 `resetExpression: false`，或显式传入 `resetExpression: true` 时，同步复位表情至中性。 |
| `playLine(target, line: PlayLineSpec, options?: PlayLineOptions): Promise<void>` | 播放单句语音/静音口型同步 + 打字机台词 + 可选表情/粒子/气泡。自动从 WAV 头或字数推算时长；默认对 2.5D 目标（无 `target.setMotion`）启用 `snap25DWeight`（非零权重吸附为 `1.0` 防双眼重影），并在语音结束或 `stop()` 时自动复位表情至中性。返回的 Promise 在音频启动与结束监听就绪时 resolve（自然结束请用 `options.onComplete` 或观察 `playing()`）。 |
| `playScript(target, script: PerformanceScript, options?: RunPerformanceOptions): Promise<void>` | 按时间轴执行完整多节点剧本（语音/静音口型、表情、短动作、视线、眨眼、打盹、粒子、气泡、VRM `motion` 与分段台词）。剧本自然结束默认恢复 `lookAt(null, 0)` 并将表情回退至中性（除非 `script.resetExpressionOnComplete === false`）。 |

### 组件、工具函数与常量

| 导出 | 说明 |
|---|---|
| `StageEffectsLayer` | 纯 WGSL GPU `<Shader>` 粒子层。Props：`{ effect: StageEffectKind; intensity?: number; paused?: boolean }`。 |
| `AvatarStageOverlay` | 组合覆盖层（粒子层 + 四角情绪气泡 + 底部打字机台词卡片）。Props：`{ director: StageDirector; paused?: boolean; compact?: boolean }`（`compact` 适用于悬浮桌宠小窗）。 |
| `wavDurationMs(bytes: Uint8Array): number \| null` | 解析 RIFF/WAVE PCM 头并返回音频时长（毫秒），非法数据返回 `null`。 |
| `STAGE_EFFECT_MODES` | `Record<StageEffectKind, number>`，粒子种类到 WGSL `uniforms.mode` 的映射（`none: 0, sakura: 1, snow: 2, maple: 3, confetti: 4, hearts: 5, sparkles: 6`）。 |
| `STAGE_PARTICLE_SHADER_WGSL` | 内置 60fps WGSL 粒子着色器源码字符串（带逐粒子距离平方剔除）。 |

### 导出类型

| 类型 | 定义要点 |
|---|---|
| `StageEffectKind` | `"none" \| "sakura" \| "confetti" \| "snow" \| "maple" \| "hearts" \| "sparkles"` |
| `ReactionGlyph` | `"sparkle" \| "heart" \| "music" \| "snowflake" \| "leaf" \| "party" \| "moon" \| "flame" \| "quote"` |
| `ReactionAnchor` | `"top-left" \| "top-right" \| "mid-left" \| "mid-right"` |
| `ReactionTone` | `"accent" \| "rose" \| "warm" \| "cool"` |
| `ReactionSpec` | `{ id, label, glyph?, anchor?, tone?, durationMs? }` |
| `SubtitleMeta` / `SubtitleState` | `{ speaker?, mood?, fullText }` / `{ speaker?, mood?, fullText, visibleText, progress, speaking }` |
| `AvatarActionId` | `"nod" \| "shake" \| "tilt" \| "hop" \| "shy"` |
| `AvatarDirectorTarget` | 统一目标接口（`Player` 与 `VrmBody` 均满足）：`setExpression`、`act`、`lookAt`、`blink`、`setAway`、`speak`、`lipSync`、`stopSpeaking`、`clearMouth`、可选 `readonly speaking`、`setMotion?`、`stopMotion?` |
| `PerformanceCue` | `{ atMs, expression?, action?, gaze?, blink?, away?, effect?, effectIntensity?, reaction?, motion?: string \| null, subtitle? }` |
| `PerformanceScript` | `{ id, title, subtitle, mood, speaker?, effect, effectIntensity?, voiceId?, line, durationMs, resetExpressionOnComplete?, cues: readonly PerformanceCue[] }` |
| `RunPerformanceOptions` | `{ playAudio?, resolveVoice?, onExpressionChange?, onAwayChange?, onComplete? }` |
| `PlayLineSpec` | `{ text, wav?, bytes?, speaker?, mood?, expressionId?, weight?, durationMs?, holdMs?, effect?, effectIntensity?, reaction?, resetExpressionOnComplete? }` |
| `PlayLineOptions` | `{ playAudio?, snap25DWeight?, onExpressionChange?, onAwayChange?, onComplete? }` |
| `StageDirectorOptions` | `{ defaultSpeaker?: string }` |

---

## VRMA 与全身动作指南

### 1. 内置动作 vs `.vrma` 片段 ID

- **内置程序化动作**（无需外部文件，直接传给 `setMotion` 或 `playMotionSequence`）：
  | ID | 说明 | 默认单周期时长（用于序列 `repeat` 计算） |
  |---|---|---|
  | `"idle"` | 轻呼吸与自然站姿微晃 | `3.0s` |
  | `"walk"` | 原地自然步态循环（约 81 spm） | `3.0s` |
  | `"wave"` | 右手招手 + 躯干前倾 | `3.0s` |
  | `"dance"` | 律动摇摆 | `4.0s` |
  | `"jump"` | 轻跃 | `2.2s` |
  | `"spin"` | 转圈 | `3.2s` |
- **外部 `.vrma` 动作库片段**：
  - 调用 `addVrma(bytes, fileName, playNow?)` 或 `addVrmaFile(path, playNow?)` 加载后，会基于片段名生成形如 `"vrma:<slug>"` 的唯一 id（重复名自动追加 `-2`、`-3` 后缀，显示名追加 `#2`、`#3`），并**保留动作库中已有的其他片段**。
  - `playNow` 省略或为 `true` 时立即切换播放该片段；传 `false` 仅预加载入库，供后续 `setMotion(info.id)` 或 `playMotionSequence(...)` 调用。
  - 传入 `"vrma"` 给 `setMotion` / `playMotionSequence` 会自动解析为最近一次加入的 `.vrma` 片段；也支持直接用片段显示名匹配。

### 2. 编排队列（`playMotionSequence`）、`repeat` 与 Crossfade

每个 `VrmMotionStepIn` 支持：
- `id`：内置动作 id、`"vrma"`、`vrma:*` id 或已加载片段显示名。
- `repeat`（默认 `1`）：播放的完整周期次数。**`repeat: 0` 表示无限循环/停留在该步骤**（适合作为序列末尾的常驻待机或持续舞蹈动作）。
- `duration`（秒，可选，下限 `0.05s`）：若显式指定，则**优先于 `repeat`**，按固定时长推进到下一步。
- `blend`（秒，范围 `0..2`，默认 `0.25`）：从上一动作（或站姿）平滑过渡的时长，采用 smoothstep 曲线对全部骨骼做四元数 `slerp`、对 `hips` 位移与表情/视线做线性插值。
- `speed`（倍速 `0..4`，默认 `1.0`）：该步骤独立倍速，与全局 `setMotionSpeed()` 相乘生效。
- 队列末尾：若 `loopSequence` 为 `true` 则平滑切回第 0 步循环；否则清空队列并经 `0.25s` 平滑回到默认站姿。

### 3. 根位移模式（`setMotionRootMode`）

| 模式值 | 行为 |
|---|---|
| `"follow"`（默认） | 保留全部 `hips` 根位移，并由相机平滑跟随水平 XZ 大幅位移，避免角色走出画面。 |
| `"in-place"`（兼容 `"inplace"`） | 剥离水平 X/Z 根位移，仅保留垂直 Y 起伏/下蹲，使角色始终留在画面中央。 |
| `"raw"` | 原样应用 `hips` 根位移且不启用相机跟随。 |

### 4. 支持的 `.vrma` 轨道

遵循 `VRMC_vrm_animation` 1.0 规范，支持 `LINEAR`、`STEP`、`CUBICSPLINE` 三种 glTF 插值：
- **Humanoid 骨骼旋转**：支持全部 55 根标准人形骨骼；加载时应用官方归一化重定向公式 `R_parent_world * q_local * R_world^-1`，播放时自动适配 VRM 1.0（朝 `+Z`）与 VRM 0.x（朝 `-Z`）。
- **`hips` 根位移**：自动按目标角色与动画骨架的 `hips` 静息高度比（`target_hips_y / hips_rest_world_y`，钳位 `0.2..5.0`）缩放。
- **视线轨道（`lookAt`）**：将 `VRMC_vrm_animation.lookAt.node` 的旋转转为头部局部 `(yaw, pitch)`，优先于自动 idle / 手动 `lookAt` 驱动眼骨或眼动 Morph。
- **表情轨道（`expressions.preset` / `expressions.custom`）**：读取对应节点 `translation.x`（钳位 `0..1`），支持 `blink` / `blinkLeft` / `blinkRight`、口型元音（`aa`/`ee`/`ih`/`ou`/`oh`）及情绪表情（`happy`/`relaxed` 等），并与语音口型及眨眼安全叠加（取较大值，且 `.vrma` 含眨眼轨道时不与自动眨眼冲突）。

### 5. 常见加载拒绝原因（`.vrm` / `.vrma`）

为防止损坏或恶意文件在渲染线程引发越界或 OOM，加载期会强制校验并拒绝以下文件：
- 非二进制 glTF 2.0（缺少 `glTF` 魔数或版本非 `2`，或 JSON 区块截断/无法解析）。
- `.vrma` 缺少 `extensions.VRMC_vrm_animation`，或没有任何可用的骨骼旋转、`hips` 位移、`lookAt` 或表情轨道。
- `.vrm` 缺少有效 VRM 0.x/1.0 扩展、缺少人形骨架或无网格。
- 引用外部文件 URI（仅允许内嵌二进制块或 `data:*;base64,...`）。
- 使用未内置解码器的压缩扩展：`KHR_draco_mesh_compression`（Draco）、`EXT_meshopt_compression`（Meshopt）或 `KHR_texture_basisu`（KTX2）。需以未压缩格式重新导出。
- 超过安全上限（`VRM_LIMITS`）：JSON > 32 MB、总顶点数 > 16M、单张纹理边长 > 8192 px 或总像素数 > 512M。

---

## 运行与测试说明

- 无头 `nsh test` 下 GPU view 不会执行真实 Metal/wgpu 绘制，TSX 集成测试验证状态、控制流与读数；真实窗口 GPU 渲染与视觉验证使用 `nsh test --target macos`。
- 2.5D 角色加载（`Player.loadFiles`）只接受 LivLiv 包，不接受 `.vrm` 文件；VRM 3D 模型请使用 `VrmBody`。
