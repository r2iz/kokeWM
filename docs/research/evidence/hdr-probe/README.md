# HDR プローブ(M1a 段階 4 のスクラッチ)

M1b の HDR の設計のために、kokewm が駆動するコネクタ(DP-2)で 2 つの問いに答える小さなプログラム(計画 `docs/design/m1a-plan.md` の段階 4 の「4. HDR プローブのスクラッチ」)。

- `Colorspace` と `HDR_OUTPUT_METADATA`(と `max bpc`)は、ALLOW_MODESET なしで TEST_ONLY を通るか。
- 実際に切り替えたときに暗転するか(目視)。

ここにあるのは、S3 で使ったソース、`Cargo.lock`、fixtures(`drm_info.json` はこの機械の card1 の事実の写しで、EDID は blob の番号だけ)。workspace の外の crate で(空の `[workspace]` で切り離している)、ライセンスは GPL-3.0-or-later。元は `target/scratch-hdr-probe`(M1a の段階 5 の決定 8 で、証拠としてコミットした)。

## ビルドと試験

```sh
flock target/locks/build.lock scripts/capped.sh --mem 8G --timeout 900 -- \
  env CARGO_TARGET_DIR=target/scratch-hdr-probe/target CARGO_BUILD_JOBS=2 \
  TMPDIR=$PWD/target/tmp-hdr-probe-build cargo build --offline --locked \
  --manifest-path docs/research/evidence/hdr-probe/Cargo.toml
```

`cargo test` も同じ形で回す(偽物の装置の上の試験 106 件)。`scripts/tty-run.sh` は、できた `target/scratch-hdr-probe/target/debug/hdr-probe` を使う。

## 動かし方(ユーザーが VT3 で、`scripts/tty-run.sh` から)

- `hdr-probe`: seat を開き、DP-2 と今の CRTC、primary プレーン、PREFERRED の mode を選ぶ。始めの値(Colorspace、HDR_OUTPUT_METADATA、max bpc、Broadcast RGB、GAMMA_LUT、DEGAMMA_LUT、CTM、VRR_ENABLED、EDID の HDR の静的メタデータ)を読む。試験画像(値は最大 148/255、PQ で約 203 cd/m²)を基準の commit で出し、5 通りの変種を ALLOW_MODESET なしとありの TEST_ONLY で試して表にする。
- `hdr-probe-commit`: 上に加えて、(e)(max bpc 10、BT2020_RGB、メタデータ)を実際に commit して HDR にし(画像 2、8 秒)、SDR に戻す(画像 3、3 秒)。
- `hdr-restore`: Colorspace を Default に、メタデータを 0 にするだけ(非常時用)。
- `--dry-run`(エージェント用): seat を使わず、`/dev/dri/card1` を読むだけで開き(VT2 が active なときだけ。開いた後に AUTH_MAGIC(0) が EACCES でなければ閉じて断る)、組み立てた要求を出す。blob も commit も作らない。`--facts <drm_info の写し>` なら装置を開かない。

**どの道でも SDR に戻す**: 正常な終わり、INT / TERM / HUP / QUIT / TSTP、Drop のガード、panic(巻き戻しの間)、60 秒の上限。戻しは始めの値をブロックする commit で書き、読み直して確かめる。seat の pause の後はカーネルが断る(終了コード 3。`hdr-restore` を回すか、デスクトップに戻る)。KILL されたときは戻さない。

**終了コード**: 0 済んで戻した、1 途中で終わったが戻した、2 使い方、3 戻せなかった(`hdr-restore` を回す)、4 断った(何も commit していない)、101 panic(巻き戻しの間に戻した)。`tty-run.sh` はこれを「next:」の案内にする(124 / 137 と、それ以外は、ログに読み直した戻しがあるかで決める)。

## 安全のレビュー(M1a 段階 4 の段 C)

- 戻しの経路、`--dry-run` の守り、触るもの(DP-2 の CRTC、コネクタ、primary プレーンだけ)、画像の値(148/255 まで)を、読むだけのレビューと反証役で確かめた。
- 直したこと: 実行の前にプローブ用の抜け方を出す、画像 3 の後の暗転はプローブが画像を外すためと手順に書く、終了コード 101 / 124 / 137 の案内はログの「restore ok」で決める、logind が pause を届ける前のマスターの喪失による EACCES は TEST_ONLY の答えに数えず seat の pause として止める(`master_lost`、試験 2 本)。

## S3 の結果(2026-10-01、`docs/research/evidence/tty-s3/`)

- TEST_ONLY は 5 通りとも ALLOW_MODESET が要った(max bpc 10 だけでも)。drm.debug では、i915 はどれも fastset にせず full modeset を強制した(10 bpc の 4K60 は HBR2 x4 に入らずリンクが HBR3 に変わる。Colorspace だけでも infoframe と VSC SDP が変わる。メタデータは pipe の bpp を 30 に上げる)。
- 実際の切り替えは 2 回とも、パイプが 41 ms 消えるリンクの学習し直しで、ioctl は 9–10 ms、フリップのイベントまで 119–125 ms。モニタは約 3 秒暗くなった(モニタの再同期。ユーザーの目視)。画像 2 でモニタが HDR になった。
- 戻しは 3 回とも読み直して一致した。HDR から SDR へのブロックする戻し(信号や panic のとき)は、実機では通っていない。
- 測ったのは 4K60 だけ。デスクトップの 143.998 Hz(VRR、6 bpc、HBR3)での HDR が DSC なしに入るかは試していない。
