# Demo Assets & Credits

> **Scope Note**: The licenses listed below apply **strictly to the bundled showcase assets under `assets/`** and do **not** apply to the repository's source code, which is licensed separately under the **MIT License** (see [../LICENSE](../LICENSE)).

All tracked bundled assets in this repository are cleared for public distribution and local developer testing:

## 1. 2.5D LivLiv Avatar — `assets/p01.livliv` (Kujira)

- **Format**: `.livliv` archive (`livliv-model` v4 manifest, `1024×1536`, 42 layers, 13 localized expressions, 2 cheek soft parts)
- **License**: **CC BY-NC-SA 4.0** (Attribution-NonCommercial-ShareAlike 4.0 International)
- **Source**: Bundled showcase character for **LivLiv Studio** (demonstrating 2.5D head/body rig, expressions, soft-part cheek pinching, lip-sync, and desktop pet mode).

## 2. 3D VRM Avatar — `assets/vrm/sendagaya_shino.vrm` (Sendagaya Shino v2.0)

- **Format**: VRM 1.0 (`Sendagaya_Shino`, `v2.0`)
- **Author**: `coati`
- **License**: **VRM 1.0 License** (`https://vrm.dev/licenses/1.0/`)
  - `avatarPermission`: `everyone`
  - `commercialUsage`: `corporation`
  - `allowRedistribution`: `true`
  - `modification`: `allowModificationRedistribution`
  - `creditNotation`: `unnecessary`

## 3. VRM Full-Body Animations — `assets/vrma/`

Original `VRMC_vrm_animation` 1.0 (`.vrma`) clips authored for **LivLiv Studio** (30 fps, humanoid skeleton + `hips` translation + `lookAt` gaze + facial expressions):

| File | Clip Name | Length | Tracks | License |
| --- | --- | --- | --- | --- |
| `demo_greeting.vrma` | `Greeting Wave` | 4.0 s | Humanoid bones, `hips`, `lookAt`, `happy`, `aa`, `blink` | **CC0 1.0** (Public Domain) |
| `demo_groove.vrma` | `Rhythm Groove` | 4.8 s | Humanoid bones, `hips`, `lookAt`, `happy`, `relaxed`, `blink` | **CC0 1.0** (Public Domain) |

## 4. Expressive Chinese Voice Pack — `assets/voices/kujira_*.wav`

Synthesized locally on Apple Silicon using **kikyo** (`voxcpm2`, Apache 2.0, 48 kHz 16-bit mono PCM WAV — original synthetic character voice created via **Voice Design** anchor + **Controllable Cloning** across 6 emotions):

| File | Mode & Style Instruction | Line |
| --- | --- | --- |
| `kujira_snow_wonder.wav` | Voice Design Anchor · 十八岁元气治愈系少女，清脆甜美温暖，带温柔气声与自然笑意 | 哇，下雪了！你看窗外亮晶晶的雪花，好想和你一起去接住它呀。 |
| `kujira_greeting.wav` | Controllable Cloning · 开心元气，清脆甜美温暖，语调轻快上扬带阳光微笑感 | 嗨！终于等到你啦，今天也要和我一起元气满满地出发哦！ |
| `kujira_celebrate.wav` | Controllable Cloning · 特别惊喜兴奋，雀跃欢快地赞叹，清甜温暖充满笑意 | 太棒啦！真的成功了呢！快看看这满屏的惊喜，全都是给你的！ |
| `kujira_shy.wav` | Controllable Cloning · 害羞软糯，轻声细语，带娇羞与温柔气声，语速偏慢 | 唔，别一直盯着我看啦，怪不好意思的，心跳都变快了呢。 |
| `kujira_tsundere.wav` | Controllable Cloning · 傲娇娇嗔，开头轻哼小倔强，后半句语气转软带甜美笑意 | 哼！才不是在等你呢！不过，既然你都来了，就勉强原谅你吧。 |
| `kujira_sleepy.wav` | Controllable Cloning · 略带困意的温柔少女声线，轻柔温暖慢条斯理哄睡感 | 好像有点困了呢。今晚也辛苦你啦，早点休息，晚安哦。 |
