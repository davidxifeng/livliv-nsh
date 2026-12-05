# livliv-nsh

[English](README.en.md) | 日本語 | [简体中文](README.md)

![livliv-nsh — ネイティブ 2.5D & 3D アバターエンジン・ステージ演出・デスクトップペット](assets/card_intro.png)

**[LivLiv](https://github.com/livliv-dev/player) 2.5D** キャラクターおよび **VRM 3D** アバタープレイヤーの **[Native Shell (NSH)](https://github.com/longbridge/nsh)** 実装と、再利用可能な `nshm` 拡張パッケージです。モデルのパース、物理シミュレーション、wgpu レンダリングはすべて Rust 側の専用レンダリングスレッドで動作し、フレームごとのデータ受け渡しで QuickJS 境界をまたぐことはありません。

リポジトリには完全な **LivLiv Studio** デモアプリと、すぐに動かせる同梱デモアセット（2.5D キャラクター `Kujira`、3D VRM 1.0 キャラクター `Sendagaya Shino`、`.vrma` 全身モーション 2 本、感情表現豊かな中国語ボイス 6 本）が含まれています。各アセットのメタデータと個別のライセンス条件は [assets/CREDITS.md](assets/CREDITS.md) を参照してください。

<https://github.com/user-attachments/assets/707ab437-ca50-4843-9334-ef9fe17f3593>

## 主な機能

- **2.5D LivLiv モデル**：`livliv-model` v4（v3 `livemaker-puppet` へ自動フォールバック）、`.livliv` ZIP（トップレベルの単一ディレクトリを自動除去）、展開済みディレクトリに対応しています。メッシュ変形、髪とソフトパーツ（`cheek` / `ear` / `mass`）のスプリング、全身フレーミング（`frame` / `whole` / `knee`）と `setView`、オフスクリーン白目マスキング、口パクフレーム、多言語ラベル対応の表情、タッチ反応を備えています。
- **3D VRM & `.vrma` モーションシステム**：VRM 0.x / 1.0（MToon / PBR Standard / Unlit、アウトライン、透明ソート、スケルタルスキニング + 任意数の Morph Target、O(N) SpringBone 物理）、内蔵 6 種の全身モーションとマルチクリップ `.vrma` ライブラリ / キュー制御、フレーミングプリセット（`bust` / `full` / `face`）付き 3D オービットカメラに対応しています。
- **音声リップシンク & オンデバイス顔トラッキング**：WAV デコードとネイティブサンプルレートでの `cpal` 再生（`audio` feature）、24 kHz DSP による包絡線・母音リップシンク（`speak`、無音の `lipSync`、外部駆動の `setMouth`）を提供します。オプションの `camera` feature により macOS `AVFoundation` + Apple `Vision` を用いたオンデバイス顔トラッキングにも対応し、停止処理はバックグラウンドスレッドで非同期実行されます。
- **ステージ演出 & 浮遊デスクトップペット**：`StageDirector` により 2.5D / 3D 双方のアバターで単発セリフ演出（`playLine`）と複数キューのパフォーマンススクリプト（`playScript`）を統一的に制御できます。WGSL GPU パーティクルエフェクト（`sakura` / `snow` / `maple` / `confetti` / `hearts` / `sparkles`）、フローティングリアクションバッジ、タイプライター字幕、スマートクリックスルー + `Cmd`/`Ctrl` ドラッグ対応の透過浮遊デスクトップペットウィンドウを搭載しています。

## クイックスタート

### 前提条件

- **macOS**（Apple Silicon / Metal。`nsh test --target macos`、デスクトップペットのクリックスルー、オプションの `camera` 顔トラッキングは macOS 向けです）
- **Rust ツールチェイン**（Rust 1.85+ / Edition 2024）
- **[Native Shell (`nsh`)](https://github.com/longbridge/nsh) CLI**（`PATH` が通っていること）

```sh
nsh run                                          # LivLiv Studio インタラクティブデモを起動（TSX ホットリロード対応）
nsh check                                        # Rust チェック + .nsh/types/livliv-nsh-native.d.ts 再生成 + TS 型チェック
nsh build                                        # QuickJS バンドル + 静的 Tailwind / token チェック
nsh test                                         # Rust ユニット / VRM 合成テスト + ヘッドレス TSX テスト（完全無音）
nsh test --target macos                          # 実際の macOS AppKit + Metal ウィンドウで実行・検証
cargo test --manifest-path ext/livliv-nsh-native/Cargo.toml --features camera -- camera
```

### トラブルシューティング

- **オフラインビルド（`CARGO_NET_OFFLINE=true`）**：ローカル証明書やオフラインキャッシュ制限のある環境（依存クレートがキャッシュ済みの状態）では、`nsh check` / `nsh build` / `nsh test` / `cargo test` の先頭に `CARGO_NET_OFFLINE=true` を付けて実行してください。crates.io への接続による TLS 証明書検証エラーを回避できます。
- **macOS のビルド警告**：ビルドスクリプト実行時の rustup `rust-objcopy` による `libLLVM.dylib` 通知や、開発ホストの `warn macos: Tokens(...)` 出力は無害です。
- **Rust や `nsh.json` の変更後は `nsh run` を再起動**：ホットリロードは TSX のみ対応しています。Rust エクスポートや `capabilities` を変更した場合はホストプロセスの再起動が必要です。
- **透過浮遊ウィンドウのクリックスルー**：`pointerEvents: "box-none"` または `"none"` を使用する場合、ホスト側の `nsh.json` で `"windows": { "overlay": true }` を宣言してください（`"windows": true` だけではクリックスルー属性が暗黙的に無効化されます）。

## 他の NSH アプリへの `nshm` 組み込み

### 1. `nsh.json` の依存関係と Cargo Features の設定

ホストアプリの `nsh.json` に `ext/livliv-nsh-native` を追加します。

```json
{
  "dependencies": {
    "livliv-nsh-native": {
      "path": "../livliv-nsh/ext/livliv-nsh-native"
    }
  }
}
```

利用可能な Cargo features（定義は [ext/livliv-nsh-native/Cargo.toml](ext/livliv-nsh-native/Cargo.toml)）：

- **`audio`（デフォルト有効）**：`speak(wavBytes)` 向けのローカル `cpal` オーディオ出力を有効化します。
- **`camera`（オプション）**：macOS `AVFoundation` + Apple `Vision` によるオンデバイス顔トラッキングを有効化し、パッケージのメタデータに `NSCameraUsageDescription` を自動追加します。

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

> **自前のオーディオプレイヤーを使う場合**：ホストアプリ側で TTS や音声再生を行う場合は、デフォルトの `audio` feature を無効化するか、`speak()` の代わりに `lipSync(wavBytes)` を呼ぶことで、ローカルのオーディオ出力デバイスを占有せずにリップシンクを動作させられます。2.5D と 3D のアバターは `Player` / `VrmBody` と `LivLivView` / `VrmAvatarView` を通じて統一的に管理できます。

### 2. TSX でのアセット読み込みとレンダリング

アプリにバンドルするアセットには `?url` インポートと `fetch(url)` → `arrayBuffer()` の使用を推奨します（2.5D `.livliv` は `player.loadZip(bytes)`、3D `.vrm` は `vrmBody.loadFiles([{ path, bytes }])`、`.vrma` は `vrmBody.addVrma(bytes)`、`.wav` は `director.playLine` に渡します）。`capabilities.fs.read` は不要で、ヘッドレステスト、`nsh run`、リリースバンドルのすべてで同一に動作します。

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
      text: "嗨！今天也一起元气满满地出发吧！", // 同梱の中国語ボイスに対応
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

ユーザーのディスク上にある `.livliv` や `.vrm` ファイルを読み込む場合は、`capabilities.fs.read` を宣言した上で `player.loadFile(path)` / `player.loadDir(dir)` または `vrmBody.loadFile(path)` を呼び出し、`<VrmAvatarView body={vrmBody} revision={rev()} />` で描画してください。完全な API 仕様は [API.md](API.md) を参照してください。

## ドキュメント

- [API.md](API.md) — `livliv-nsh-native`、`/views`、`/stage` の完全な API リファレンスと VRMA モーションガイド
- [ARCHITECTURE.md](ARCHITECTURE.md) — ハンドル登録、マルチビューのフレーム進行、2.5D/VRM/オーディオ/カメラのパイプライン、`.livliv` パッケージ形式仕様
- [CHANGELOG.md](CHANGELOG.md) — バージョンと最近の重要な変更履歴
- [AGENTS.md](AGENTS.md) — 開発者/エージェント向けの設計上の不変条件（インバリアント）と注意点ガイド
- [assets/CREDITS.md](assets/CREDITS.md) — 同梱デモアセットの一覧とライセンス（**`assets/` のアセットのみに適用され、ソースコードには適用されません**）

## リポジトリ構成

<details>
<summary>リポジトリ全体のディレクトリ構成を展開</summary>

```text
App.tsx                              LivLiv Studio デモアプリのエントリ（ウィンドウとショートカットの組み立て）
App.test.tsx                         ヘッドレス & --target macos 実ウィンドウテスト
nsh.json                             デモホストマニフェスト（capabilities.windows.overlay、camera feature）
theme.json                           Light / Dark のセマンティックテーマトークン
README.md / README.en.md / README.ja.md / API.md / ARCHITECTURE.md / CHANGELOG.md / AGENTS.md / LICENSE
assets/                              （追跡対象の同梱デモアセット。その他のローカルテスト用アセットは gitignore 済み）
├── card_intro.png                   README ヒーローバナー画像
├── p01.livliv                       同梱 2.5D キャラクター Kujira（livliv-model v4）
├── vrm/sendagaya_shino.vrm          同梱 3D キャラクター Sendagaya Shino（VRM 1.0）
├── vrma/                            demo_greeting.vrma / demo_groove.vrma（CC0）
├── voices/kujira_*.wav              感情表現豊かな中国語ボイス 6 本（48 kHz PCM WAV）
└── CREDITS.md                       同梱アセットの出典とライセンス
src/                                 LivLiv Studio アプリのソース
├── avatar/                          モデル状態、ロードランタイム、制御ロジック、VRM モーションシーケンス制御
│   ├── state.ts / runtime.ts / controls.ts / vrmMotion.ts
├── pet/                             浮遊デスクトップペットのコントローラとスマート透過ウィンドウ
│   ├── petController.ts / PetWindow.tsx
├── studio/                          タイトルバー、メインステージ、右側インスペクタパネル
│   ├── TitleBar.tsx / StagePanel.tsx
│   └── inspector/{ShowTab,FaceTab,VoiceTab,RigTab,VrmMotionPanel}.tsx
├── ui/                              nsh/base ベースのセマンティックコントロール層（Controls.tsx / Icon.tsx）
├── kujiraPerformances.ts            6 種類の定義済みパフォーマンススクリプトとボイスマッピング
└── telemetry.ts                     FPS とパフォーマンステレメトリのポーリング
tests/helpers/minimalVrma.ts         テスト用の最小 `.vrma` GLB ビルダー
ext/livliv-nsh-native/               再利用可能な Rust + TSX `nshm` 拡張パッケージ（v0.2.0）
├── Cargo.toml                       features: default=["audio"]、オプション "camera"
├── build.rs                         camera feature 有効時に macOS で Vision.framework をリンク
├── nsh.json                         `livliv-nsh-native/views` と `livliv-nsh-native/stage` をエクスポート
├── tsx/
│   ├── views.tsx                    LivLivView、VrmAvatarView、PuppetGpuView、VrmGpuView
│   ├── stage.tsx                    `livliv-nsh-native/stage` 統一エントリのエクスポート
│   └── stage/                       director.ts / overlay.tsx / particles.wgsl.ts / glyphs.ts / director.test.ts
├── src/
│   ├── lib.rs                       NSH ネイティブモジュール、LivLive / Player / VrmBody バインディング、GPU レンダラ登録
│   ├── load.rs / zip.rs / model.rs / pixels.rs   2.5D パッケージ展開、v3/v4 マニフェスト検証、画像デコード
│   ├── weights.rs / lattice.rs / keyforms.rs / fullbody.rs   2.5D メッシュウェイト、ラティス、全身フレーミング
│   ├── sim.rs / idle.rs / actions.rs / params.rs / deform.rs / state.rs / gpu.rs   2.5D シミュレーションと wgpu レンダリング
│   ├── parts/{mod,read,field,spring,reaction}.rs 2.5D ソフトパーツ（頬・耳・揺れ物 / mass）の物理とタッチ反応
│   ├── glb.rs / vrm.rs / vrm_mesh.rs / vrm_material.rs / vrm_meta.rs   VRM 0.x/1.0 のロードとアセットデータモデル
│   ├── vrm_vrma.rs / vrm_motions.rs / vrm_anim.rs   `.vrma` パース、内蔵全身モーション、キュー制御
│   ├── vrm_pose.rs / vrm_spring.rs / vrm_body.rs   VRM ポーズ評価、O(N) SpringBone、マルチビューのステッピング
│   ├── vrm_view.rs / vrm_draw.rs / vrm_gpu.rs / vrm_dfg.rs / vrm_wgsl.rs   VRM wgpu 共有パイプラインとレンダリング
│   ├── voice.rs / dsp.rs            WAV デコード、ネイティブサンプルレートの cpal 再生、24 kHz リップシンク包絡線/母音分析
│   └── camera.rs / track.rs / filters.rs / math3.rs   macOS AVFoundation + Vision による顔トラッキングとスムージング
└── tests/golden/                    VRM 0.x/1.0 の合成レンダリングとメタデータ検証用テストフィクスチャ
```

</details>

## ライセンス

- **ソースコード**：本リポジトリのソースコードは **MIT License** の下で公開されています。詳細は [LICENSE](LICENSE) を参照してください。
- **同梱デモアセット**：[assets/CREDITS.md](assets/CREDITS.md) は `assets/` 以下のデモモデル・モーション・ボイスアセットの個別ライセンス条項のみを対象としています（例：`assets/p01.livliv` は CC BY-NC-SA 4.0、`assets/vrm/sendagaya_shino.vrm` は VRM 1.0 License、`assets/vrma/` は CC0 1.0）。ソースコードには適用されません。
