# 架构说明（ARCHITECTURE）

本文档说明 `livliv-nsh` 与 `ext/livliv-nsh-native` 的线程模型、句柄注册、多视图帧步进、2.5D / 3D VRM 渲染管线、音频/摄像头子系统以及 `.livliv` 包格式规范。公开 TSX 接口详见 [API.md](API.md)，开发期不变量与避坑项见 [AGENTS.md](AGENTS.md)。

---

## 1. 句柄注册与多视图线程模型

`livliv-nsh-native` 的核心设计原则是**热路径零 JS 往返**：TSX 仅通过轻量句柄（`Player.id` / `VrmBody.id`）发送控制指令，每个 GPU 视图在其独立 NSH 渲染线程中直接读取 Rust 状态并提交 wgpu 命令。

```mermaid
flowchart LR
  subgraph JS["QuickJS 线程 (TSX)"]
    P["Player (id)"]
    V["VrmBody (id)"]
    PV["PuppetGpuView / LivLivView"]
    VV["VrmGpuView / VrmAvatarView"]
  end

  subgraph REG["全局句柄注册表 (Rust)"]
    PR["state::PLAYERS (Vec&lt;Option&lt;Arc&lt;PlayerState&gt;&gt;&gt;)"]
    VR["vrm_body::BODIES (BTreeMap&lt;u32, Arc&lt;Body&gt;&gt;)"]
  end

  subgraph RT["NSH 渲染线程 (每视图独立 Surface)"]
    G1["gpu::Puppet (Studio 视图)"]
    G2["gpu::Puppet (桌宠视图)"]
    V1["vrm_view::VrmView (Studio 视图)"]
    V2["vrm_view::VrmView (桌宠视图)"]
  end

  P -- "register / unregister" --> PR
  V -- "register / unregister" --> VR
  PV -- "handle prop" --> G1
  PV -- "handle prop" --> G2
  VV -- "handle prop" --> V1
  VV -- "handle prop" --> V2
  G1 -- "state::get(id)" --> PR
  G2 -- "state::get(id)" --> PR
  V1 -- "vrm_body::get(id)" --> VR
  V2 -- "vrm_body::get(id)" --> VR
```

- **2.5D 句柄表（`state.rs`）**：`PLAYERS` 是槽位复用的 `Vec<Option<Arc<PlayerState>>>`，句柄从 `1` 开始分配（永不为 `0`）。`Player::dispose()` / `Drop` 调用 `state::unregister(id)` 并在卸载时停止语音/摄像头；仍挂载的视图持有 `Arc<PlayerState>` 直至切换 `handle` 或销毁。
- **3D 句柄表（`vrm_body.rs`）**：`BODIES` 是单调递增 `u32` 键的 `BTreeMap<u32, Arc<Body>>`，与 `Player` 独立编号。`VrmBody::dispose()` / `Drop` 调用 `Body::clear()`（释放 `VrmAsset`、正在播放的语音、`MotionPlayer` 与共享 GPU 缓存）并从 `BODIES` 移除。
- **原生模块注册（`lib.rs`）**：`#[native_module("livliv-nsh-native")]` 同时注册 `LivLive` 模块、`Player` / `VrmBody` 类，以及两个 `GpuRenderer` 工厂：`livliv-nsh-native/puppet`（`gpu::Puppet::new`）与 `livliv-nsh-native/vrm`（`vrm_view::VrmView::new`）。

---

## 2. 多视图帧推进、锁域与资源共享

当主舞台（Studio）与悬浮桌宠（Desktop Pet）同时显示同一个 `Player` 或 `VrmBody` 时，两个渲染线程会在同一显示 vsync 内几乎同时调用 `render()`。两套引擎都采用 **4 ms 步进去重**，确保物理与动画在一个 vsync 周期内只推进一次：

| 维度 | 2.5D LivLiv（`PlayerState` + `gpu::Puppet`） | 3D VRM（`Body` + `vrm_view::VrmView`） |
|---|---|---|
| **步进去重** | `PlayerState::step(now)` 使用 `MIN_STEP_INTERVAL_S = 0.004`（4 ms）；无论是否暂停均先 `poll_voice()` 回收已结束音频流。 | `Body::step_at(now)` 当 `elapsed < 0.004` 时返回 `dt = 0.0` 复用本帧 `VrmPose`；无论是否加载模型均先 `poll_voice_mouth()` 回收音频。 |
| **锁粒度** | `step()` 在锁 `loaded` 前先采集语音与追踪器；`render()` 仅在 `with_loaded` 短临界区内做模型/顶点上传、`draw_snapshot` 拷贝和 `prepare_masks`，所有离屏眼白遮罩和主色彩 pass 编码均在**锁外**完成。 | `step_at()` 返回轻量的 `StepSnapshot`（`revision`、`Arc<VrmAsset>`、`fit`、`camera`、`root_follow_xz`）；静态 GPU 上传在**无 `Body` 锁**下完成；`with_pose_at(revision, ...)` 仅在提交绘制时短时间借用 `VrmPose`。 |
| **GPU 资源共享** | 每个 `gpu::Puppet` 持有自身 Surface 对应的 pipeline、纹理与 `DrawModel`；每帧只按 `anim.version() != uploaded_anim` 上传发生形变的可见层顶点位置。 | `VrmAsset`（不可变网格/贴图/骨架/弹簧拓扑）以 `Arc<VrmAsset>` 共享；`Body::shared_gpu()` 维护跨视图共享的 `Arc<VrmGpu>`（管线、采样器、Mip 生成器）与按 `(gpu_id, asset)` 缓存的 `Arc<UploadedAsset>`（静态顶点/索引/Morph Delta/纹理/材质 BindGroup）；每个视图仅持有轻量的 `ViewModel`（动态 uniform/storage 缓冲与 `DrawScratch`）及栈上独立计算的 `Frame`（各视图宽高比互不覆盖）。 |

---

## 3. 2.5D LivLiv 管线

```mermaid
flowchart LR
  SRC["ZIP / 目录 / FileEntry"] --> LOAD["load.rs + zip.rs<br/>安全校验 & 图像解码"]
  LOAD --> DEF["model.rs<br/>v3→v4 降级 & 范围校验"]
  DEF --> BUILD["weights.rs + lattice.rs + keyforms.rs<br/>网格构建 & 蒙皮权重"]
  BUILD --> STEP["state.rs (Anim::advance_full)<br/>base_params → idle → tracker → voice → actions → away → expr"]
  STEP --> PHYS["sim.rs + parts/{read,field,spring,reaction}.rs<br/>头发/全身链弹簧 & 软部件捏拉"]
  PHYS --> DEFORM["deform.rs<br/>每帧三角预计算 & 顶点形变 + 脸颊变形"]
  DEFORM --> GPU["gpu.rs<br/>分离 pos/UV 缓冲 + Dynamic Uniform + 眼白遮罩 + talk 贴图切换"]
```

关键设计点：
1. **参数分层（`state.rs` / `params.rs`）**：用户通过 `setParams` 写入 `base_params`，每帧先从 `base_params` 出发叠加 `LivelyIdle`（自带独立平滑状态）、面部追踪 `Tracker`、口型 `Mouth`、短动作 `ActionPlayer` 与 `away` 打盹，避免瞬态动画值反向污染基础姿态。
2. **软部件子系统（`parts/`）**：拆分为 `read.rs`（解析 `rig.parts`）、`field.rs`（形变权重场）、`spring.rs`（脸颊/耳朵/团块弹簧与触摸状态）与 `reaction.rs`（`ReactionState`：tap/poke/many/hold 触摸反应状态机）。
3. **表情与说话贴图切换（`deform.rs` / `gpu.rs`）**：
   - 2.5D 表情层为整脸彩绘贴片，`expr_alpha` 通过 `smooth(0.3, 0.7, weight)` 在 `[0.3, 0.7]` 区间与中性脸交叉淡入淡出。
   - 说话期间（`talk_left > 0`），`gpu.rs` 对带 `layer.talk` 的表情层切换为去嘴版本贴图，同时绘制动态口型帧（`layer.frames`）；语音结束 `0.4s` 后切回包含静态嘴型的 `layer.image`。
4. **GPU 渲染优化（`gpu.rs`）**：
   - 顶点拆分为**静态 UV 缓冲**（仅加载时上传一次）与**动态位置缓冲**（仅当 `anim.version()` 变化且图层可见或为眼白遮罩源时上传）。
   - 所有可见图层的 `Draw` uniform（32 字节对齐至设备 `draw_stride`）打包写入单一 `draw_buffer`，通过 dynamic-offset bind group 一次批量上传。
   - 眼白遮罩（`eye_groups`）在模型加载期预计算映射，离屏遮罩纹理按 32 px 步进只增不减，避免微小晃动触发纹理重建。

---

## 4. 3D VRM 管线

```mermaid
flowchart LR
  GLB["glb.rs<br/>GLB 头/URI/压缩/VRM_LIMITS 校验"] --> ASSET["vrm.rs + vrm_{mesh,material,meta}.rs<br/>不可变 Arc&lt;VrmAsset&gt;"]
  VRMA["vrm_vrma.rs (.vrma)<br/>vrm_motions.rs (内置动作)"] --> MP["vrm_anim.rs (MotionPlayer)<br/>多片段库 + 编排队列 + Slerp 混合"]
  ASSET --> POSE["vrm_pose.rs (VrmPose)<br/>55 骨骼索引 + 眼动 + 表情/口型 Morph"]
  MP --> POSE
  POSE --> SPRING["vrm_spring.rs (SpringState)<br/>预排序拓扑 + 单趟 O(N) Verlet + 缓存碰撞体"]
  SPRING --> DRAW["vrm_draw.rs + vrm_gpu.rs + vrm_wgsl.rs<br/>共享 UploadedAsset + 每视图 ViewModel + 4x MSAA"]
```

关键设计点：
1. **加载期强校验（`glb.rs` / `vrm.rs` / `vrm_spring.rs` / `vrm_vrma.rs`）**：所有 `bufferView`、accessor 边界、材质/蒙皮/骨骼/SpringBone 节点索引都在加载期一次性校验，并检查 `VRM_LIMITS` 与压缩扩展，渲染热路径不再出现越界风险。
2. **数据与状态分离（`vrm.rs` / `vrm_pose.rs`）**：
   - `VrmAsset` 不可变，持有静息节点树、网格、皮肤、材质、贴图、表情槽位（`expr_slots`）、预排序 `SpringRig` 与 `FramingMetrics`。
   - `VrmPose` 归属于单个 `Body`，复用 `expr_values` 与 `morph` 向量实现零每帧分配；`MotionSample.bones` 使用定长 `[Option<Quat>; 55]` 按 `vrm::bone` 常量索引（O(1)，无字符串扫描）。
3. **O(N) SpringBone（`vrm_spring.rs`）**：`SpringRig` 在加载期即按父子深度完成拓扑排序并缓存初始局部矩阵及其逆矩阵；`SpringState::update()` 每帧先缓存碰撞体世界矩阵，再单趟推进所有关节的 Verlet 约束与碰撞推离。
4. **着色与排序（`vrm_draw.rs` / `vrm_wgsl.rs` / `vrm_dfg.rs`）**：
   - 支持 MToon（含轮廓描边 pass）、PBR Standard（带预计算 DFG LUT）与 Unlit 材质，支持贴图 UV 变换与 4× MSAA（`SAMPLES = 4`、`Depth32Float`）。
   - 顶点着色器在骨骼蒙皮**之前**累加 Morph Target 位移/法线增量，Morph 权重存放在动态扩展的 storage buffer 中，支持任意数量 Blendshape。
   - 透明图元按视图空间深度使用 `f32::total_cmp` 稳定排序。

---

## 5. 音频口型与 macOS 摄像头子系统

### 音频与口型同步（`voice.rs` / `dsp.rs`）

- **RIFF 解析与双路采样**：扫描实际 `"fmt "` 与 `"data"` 区块（跳过 `LIST`/`JUNK` 元数据，不假设固定 44 字节偏移）。播放流直接从 WAV 原始采样率线性重采样到 `cpal` 输出设备采样率（避免经过 24 kHz 降采样带来的高频混叠）；同时另起一路 24 kHz 信号送入 `dsp.rs` 计算帧级嘴部开合包络（`envelope`）与元音特征（`vowel_track`）。
- **断线兜底与异步回收**：音频回调维护原子播放游标 `cursor`；输出流错误回调立即置位 `ended`，配合 `deadline_s = duration_s + 1.5s` 墙钟兜底，防止音频设备拔出后 `speaking` 永久卡在 `true`。结束或替换的 `cpal::Stream` 通过 `STREAM_REAPER`（后台线程 `livliv-audio-reaper`）析构，绝不阻塞渲染线程或 QuickJS 线程。
- **静音模式**：`lipSync(bytes)` 走 `Playback::Clock` 仅以墙钟采样 `env`/`vowel`，不打开 CoreAudio 设备（未启用 `audio` feature 时 `speak` 亦自动回退至此路径）。

### macOS 摄像头面部追踪（`camera.rs` / `track.rs`，`--features camera`）

- **捕获与缓存**：使用 `AVCaptureSession`（`640×480`，优先前置广角摄像头）在串行 GCD 队列回调 `CaptureDelegate`（`autoreleasepool` 包裹，遵循 `Self::alloc().set_ivars(...)` + `super(init)`）。每条队列内缓存 `VisionPipeline`（复用的 `VNDetectFaceLandmarksRequest`、ObjC 类引用与空 options 字典），避免每帧重复构造。
- **时间戳与空闲降耗**：将 `CMSampleBuffer` 的 PTS 换算至 `CMClock::host_time_clock` 单调时钟域（偏斜超过 `MAX_PTS_SKEW_MS = 1000ms` 时回退宿主时钟）；当超过 `IDLE_SKIP_MS = 500ms` 未被消费者轮询（如 `Player` 暂停）时跳过 Vision 推理以节省电量。
- **非阻塞停止**：`stopCamera()` 先置位 `detached`，再将 `Native` 句柄移交后台线程 `CAMERA_REAPER`（`livliv-camera-reaper`）解绑 delegate 并执行 `session.stopRunning()`；若随后立即再次 `startCamera()`，通过 `PENDING_STOPS` 条件变量等待前一次停止完成，确保硬件会话有序切换且不阻塞 JS 主线程。

---

## 6. `.livliv` 包格式规范

### 清单版本说明（`livliv-model` v4 与历史 v3 兼容）

- **标准清单格式**：`model.json` 使用 `"format": "livliv-model"`、`"version": 4`（仓库内置角色 `assets/p01.livliv` 即为 `livliv-model` v4）。
- **向后兼容降级（`model.rs::normalize_legacy`）**：加载器自动识别早期 `"format": "livemaker-puppet"`、`"version": 3`（或省略 `format`）的清单并在内存中就地改写为 v4 结构（将图层 `label` → `name`、`expression` → `param`、默认 `depth: 0.0`、snake_case `tuning` → camelCase 并补全 8 项默认值、表情 `hotkey` → `key`）。历史上部分文档曾将早期 `.livliv` 归档称作 "v0.3 package"，实际解析口径统一以 `model.json` 的 `version: 3 | 4` 为准。

### 归档结构与安全限制

`.livliv` 是标准未加密 ZIP（也支持未打包目录加载）：

```text
<package-root>/              # 允许整体再套一层单目录，loadFiles/loadZip 会通过 zip::package_model_json 自动剥离前缀
├── model.json               # 角色清单（必须，≤ 4 MB）
├── textures/                # 图层图像（仅允许 textures/ 下的 .webp 或 .png）
│   ├── face.webp
│   └── ...
├── keyforms.json            # 可选：头部转角 keyforms 数据（≤ 8 MB，由 model.json 的 keyforms 字段指向）
└── avatar.webp              # 可选：角色缩略图
```

- **解包限制（`zip.rs` / `model.rs`）**：最多 `2048` 个条目、解压总大小 ≤ `256 MB`、最多 `512` 个图层、画布单边 ≤ `8192 px`；不支持加密与 ZIP64；自动忽略 `__MACOSX/`、`._*`、`.DS_Store`、`Thumbs.db`；严格拒绝包含绝对路径、盘符、`.` 或 `..` 的路径逃逸。
- **核心 `model.json` 字段**：
  - `canvas: [width, height]`：模型逻辑像素尺寸。
  - `anchors`：关键定位框与基准线（`head` 椭圆、`face`、`neck_y`、`bottom_y`、`hair_root_y`，可选 `eyes`、`brows`、`brow_lines`、`jaw`、`chest`、`frame`、`hair_bottom_y`、`body`）。
  - `layers[]`：按从底到顶的绘制顺序声明图层，含 `id`、`texture`、`x/y/w/h`、`group`、`role`、`depth`、`param`、`clip`（眼白裁剪目标图层 id）、`frames[]`（口型序列帧）、`mask`（眼白遮罩图）、`talk`（说话期替换的无嘴表情图）。
  - `expressions[]`：声明可切换表情（`id`、多语言 `label` 映射、可选快捷键 `hotkey` / `key`）。
  - `rig`：运动配方（头部 `yaw/pitch/roll/bulge`、头发弹簧 `hair.{front,back,side}`、`body`、`neck`、`jaw`、`chains[]`、`lattice`、软部件 `parts`）。
  - `tuning`：覆盖默认手感的初始倍数参数；`requires`：全身模型包含 `"full_body"` 以启用 `FitMode`（`frame` / `whole` / `knee`）取景。
