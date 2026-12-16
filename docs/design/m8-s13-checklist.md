<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M8 の S13 のチェックリスト(1 回の短いセッション)

M8 の版を普段使いに入れて、短く(30–45 分)確かめるための紙(m8-plan 5 章の S13 の行、judgment-log 128.4。M7 の S12 の紙 `m7-s12-checklist.md` の形)。どれも見るだけで、試験の記録はとらない。おかしいと思ったら、そこで止めて戻してよい。

- 状態: **開いている**(2026-11-21。S13 を待つ)。R で手触りの値か操作を変えたら、その項だけを短く見直してもらう(新しい S は作らない。J-8447)。 注(2026-11-21、F の見直しの直し。judgment-log 128.6): 1 と 4 の `kokectl effects status` の行の読み(`overview sends:` は初めて送った後に出る。`effects from:` は 1 行)、3 の `.Cursors(...)` がもうあるときの足し方と `kokectl debug frames` の比べ方、5 の M7 の間に消えるものを、kokectl の出力と SDK に合わせて書き直した。確かめの中身と順は変えていない。
- 見るもの: 題の文字の影の見本、動くカーソルの見本(押し、押した瞬間の薄まり、ドラッグの向きの傾き、静まった後に CPU と GPU が静かなこと、144 Hz の画面と別の画面をまたぐこと)、expo で窓を別のワークスペースへ送ること、M7 へ戻してまた M8 へ(任意)。

## 入れ方と戻し方(ユーザーが打つ)

入れるのも戻すのもユーザーの手で打つ(エージェントは `install-session.sh` を回さない)。リポジトリの根から:

```sh
scripts/install-session.sh --commit <F の最後のコミット> --dry-run   # 何をするかだけを出す
scripts/install-session.sh --commit <F の最後のコミット>             # M8 の版を入れる(次のログインから)
scripts/install-session.sh --list                                   # current と previous を見る
scripts/install-session.sh --rollback                               # 前の版(M7)に戻す(次のログインから)
```

- `<F の最後のコミット>` は指揮が伝える、関門が緑のコミット(枝 `m8` の F の最後)。
- 入れた版は**次のログイン**から動く。動いているセッションは始めた版のまま。
- 戻すと `current` と `previous` が入れ替わる。もう一度 `--rollback` で M8 に戻る。
- 見本のファイルは入れた版に入らない。下の 2 は `git show` でコミットから取り出す(主のチェックアウトの枝はどれでもよい)。
- ログは `~/.local/state/kokewm/logs/latest.log`。

## 確かめ(5 つ)

1. **版と出どころ**(M8 での最初のログイン。2 分): 端末で `kokectl effects status`。頭の近くの `effects from:`(1 行だけ)と、その下の `overview modes from:` が `declared` で、その下に 4 つのモードが並ぶ。その後に効果の表(`effect`、`trial`、`budget` の見出し)が続く(利用者のシェーダがあれば、その節も続く)。まだ送っていないので `overview sends:` の行はない(M8 で足した行。4 で初めて送ると、モードの行の下に `overview sends: 1 (…; 0 not sent: …)` が出る)。`kokectl debug ui` の終わりの数に `text_shadows_dropped`、`cursor_rasters`、`cursor_rasters_skipped`、`cursor_raster_longest_us`、`cursor_raster_walked` が出て、どれも 0。見た目はふだんの M7 と同じ(既定のパッケージは文字の影も動くカーソルも宣言しない)。装飾とキーが既定のもの(組み込みの既定のポリシー)のままで、ログに `was put aside after it failed` の行があれば(`grep 'was put aside' ~/.local/state/kokewm/logs/latest.log`)、`docs/daily-use.md` の「自分のポリシーが脇に置かれた(普段使いの直し 5、2026-11-23)」を見る(行がなく、ログインから数秒で自分の装飾に替わったなら、版が替わった後の組み直しの間で、`docs/daily-use.md` の「M8 の版に移るとき」のとおり)。
2. **題の文字の影の見本**(10 分):
   - 自分のポリシーを脇へ置き、見本を置く(入口 `[PolicyEntry]` は 1 つだけなので、`Default.cs` を `policy/` の外へ移す):
     ```sh
     mv ~/.config/kokewm/policy/Default.cs ~/.config/kokewm/Default.cs.s13
     git show <F の最後のコミット>:policy/samples/ui-text-shadow/UiTextShadow.cs > ~/.config/kokewm/policy/UiTextShadow.cs
     ```
   - 数秒で(保存のその場の読み直し)、どの窓の題の帯も暗くなり、題の文字が青く光る。フォーカスのある窓の光が明るく、ない窓は薄い。ポインタを題に乗せると光が金色へ寄り(題の右ほど強く)、離すとばねで青に戻る。app id の小さな文字に暗い縁取りが付く。最小化、最大化、閉じるのボタンの記号には影がない。
   - 尺度の違う画面があれば、窓をそちらへ動かして、光と縁取りが同じ太さに見えることを見る(にじみ、ずれ、欠けがない)。題を変える窓(端末で別のコマンドを打つなど)では、題が変わる間に影が数フレーム消えてよい。古い題の影は出ない。
   - `kokectl debug ui` の `text_shadows_dropped` は 0 のまま。`kokectl debug census | grep -E 'ui_text_shadow|shadow_raster|shadow_work'` で影の数とバイトが見える(作業領域の `ui.text.shadow_work_bytes` は 10 秒使われないと 0 に戻る)。
   - 終わったら戻す: `rm ~/.config/kokewm/policy/UiTextShadow.cs` の後に `mv ~/.config/kokewm/Default.cs.s13 ~/.config/kokewm/policy/Default.cs`。数秒でいつもの題に戻る。この間(見本が動く間)はワークスペースのキーがない(見本には配置、Alt+Tab、Mod+Q しかない)。
3. **動くカーソルの見本**(10–15 分):
   - `~/.config/kokewm/policy/Default.cs` の頭の `using` の行に `using Koke.Policy.Sdk.Decorations;` を足し、`return policy.Build();` の前に次を足して保存する(見本 `policy/samples/ui-cursor/UiCursor.cs` の 2 つ目のカーソルと同じ。段 3 より前のホストには足さない)。`Default.cs` がもう `.Cursors(...)` を呼んでいるなら、下の `if` の塊は足さず、その呼びの引数の頭にリングの `new Cursor(...)`(`{ … }` の閉じまで)を足す(ポリシーはカーソルを 1 回で全部渡す。2 回目の `.Cursors(...)` では組めない。同じ所に当たるカーソルは先に渡したものが選ばれる):
     ```csharp
     if (context.ProtocolVersion >= 3)
         policy.Cursors(new Cursor(
             new Box
             {
                 Width = 28,
                 Height = 28,
                 CornerRadius = 14,
                 BorderWidth = 2,
                 BorderColour = Colour.FromHex("#3D8BFFCC"),
                 Background = Colour.FromHex("#3D8BFF22"),
                 ScaleX = Prop.Look(n => n.Pressed ? 0.85f : 1f),
                 ScaleY = Prop.Look(n => n.Pressed ? 0.7f : 1f),
                 Animation = Spring.With(0.2, 1),
                 OnPress = t => t.FadeTo(0.6, 120).Then().FadeTo(1, 200),
                 Rotation = Interaction.Pointer.Angle,
             },
             new Point(14, 14))
         {
             Form = CursorForm.Decorate,
             Brightness = 2,
             Live = new CursorLive { Buttons = CursorButtons.Left | CursorButtons.Right },
         });
     ```
   - 数秒で、普通のカーソルの後ろに青いリング(28 px)が付く。HDR の画面では 2 倍明るい。
   - **押し**: 左か右のボタンをどこで押しても(窓の中、題の帯、デスクトップ、expo の中、Mod+ドラッグ)リングがつぶれ、押した瞬間に少し薄くなって戻る(押しの動き。計画の「波紋」は、この見本ではこの薄まり)。放すと丸に戻る。中ボタンでは動かない。
   - **傾き**: 押したまま円を描くように動かすと、つぶれたリングの長い向きが動く向きへ回る。ゆっくり(1 秒に 60 px より遅く)動かすと、向きはその前のまま止まる(揺れない)。速く向きを変えても、回りが逆回りに跳ばない。
   - **144 Hz の画面**: 144 Hz の画面の上で、押しと放しのつぶれと戻りがなめらかに動く。押した見た目はボタンの次のフレームから出る(1 フレーム遅れ)。リングの位置はポインタから遅れない。
   - **画面をまたぐ**: 押したまま、または放して、別の画面との境をゆっくりまたぐ。境の上ではリングが両方の画面にそれぞれの尺度で描かれ、ちらつき、跳び、大きさの跳びがない。
   - **静まった後**: 動かさず、ボタンも押さずに 2 秒待ち、`kokectl debug ui | grep cursor_rasters` を 5 秒あけて 2 回打つ。`cursor_rasters` の数が増えない(絵を描き直していない)。動くものを出す窓(動画など)を隠した上で `kokectl debug frames` を 5 秒あけて 2 回打ち、出力ごとの見出し(`<出力の名>: … frames, …`)の下の、最後の `frame <番号>` の行の番号を比べる。どの出力でも変わらない(フレームを求めていない)。出力ごとに最後の 5 フレームが並ぶので、`tail` で切らない(画面が 2 つ以上なら、最後の行はリングのない出力のものでありうる)。`top` の kokewm の CPU は、リングがないときと同じくらいに戻る。
   - 重く感じたら、そのときの `kokectl debug ui` の終わりの数(`cursor_raster_longest_us` など)を控える。リングは消さずに 4 と 5 へ進んでよい。
4. **expo で窓を別のワークスペースへ送る**(5–10 分):
   - Super+E で expo を開き、あるワークスペースのタイルの中の窓を押し、8 px より大きく動かす。窓がタイルから持ち上がってポインタに付き、元のタイルからは消える。別のワークスペースのタイルの上で放すと、窓はそのワークスペースへ移り、縮図がそのタイルに収まる(放した所がもうそのタイルの描く所なら、飛ばずにそこへ収まる)。expo は開いたままで、続けてほかの窓も送れる。
   - 放した所が画面の外へはみ出す所(タイルの右下の角など)なら、窓は画面の内に収まり、縮図がそこへ飛んで収まる。最大化した窓を送ると、大きさを変えずにワークスペースだけが変わる。
   - **クリックは放した時**: 窓を押して動かさずに放すと、放した時にその窓のワークスペースを開いてその窓に移る(M7 は押した時)。
   - **やめる**: 持ち上げたまま、タイルの外で放すと、窓は元のタイルへ飛んで戻り、何も変わらない。持ち上げたまま Escape か Super+E を押すと、送らずに expo が閉じる。
   - expo を閉じ、Ctrl+Mod+矢印で送った先のワークスペースを見せると、窓がそこにある。送った窓がキーボードを持っていたなら、expo を閉じた後のキーは今見えているワークスペースの一番手前の窓へ行く。元に戻すのは、窓を元のタイルへドラッグし直すか、Ctrl+Shift+Mod+矢印。
   - `kokectl effects status` に、1 の時はなかった `overview sends:` の行が出ていて、その数が送った回数と同じ。
5. **(任意)M7 へ戻してまた M8 へ**(10 分):
   - 3 のリングを `Default.cs` に残したまま `scripts/install-session.sh --rollback` で戻し、ログインし直す。M7 の最初の 1 秒から数秒(ホストが宣言するまで。下の組めないソースを組もうとする分だけ長くなりうる)は、窓の変化がアニメーションなしで起こり、Super+E と Alt+Escape は何も開かない(M8 の写しが段 5 なので M7 はそれを使わない。ログに WARN `kokeWM's copy of the policy's declarations is not used` が 1 回)。その後は M7 のいつもどおり(expo の押しはすぐ開き、ドラッグで送れない)。
   - M7 の SDK は `CursorLive` を知らないので、`Default.cs` は組めない(ログにホストの `does not compile` の行が 1 回)。M7 は組み込みの既定のポリシー(配置、ワークスペースのキー、既定のパッケージ)で動く: 自分で `Default.cs` に足したもの(リングのほか、自分のキーや見た目)は M7 の間はない(`docs/daily-use.md` の「M8 の版に移るとき」の SDK 5 の項)。M7 で `Default.cs` を直す必要はない。
   - もう一度 `--rollback` で M8 に戻り、ログインし直す。M8 は M7 の写しで始まるので、最初の約 1 秒は expo のドラッグで送れない(押しがすぐ開く)。その後は送れる。リングは組み直しを待たずにすぐ戻る(前に組んだものを使う)。
   - 戻らずに 1–4 だけで終えてよい。

- **ログアウトの前に**(どの回も): 重い効果(閉じの zap、最小化、揺れ、expo、cube、Alt+Tab、Alt+Escape)を最後に見せてから**少なくとも 10 秒待つ**。新しい版で初めて見せた効果は 10 秒の試しの間にあり、その間に終えると次のログインで `quarantined` になる。なったら名なしの `kokectl effects reset` で戻り、そのことを伝える(`docs/daily-use.md` の「終わり方と効果の隔離」)。
- **終わったら**: 3 のリングを残すかはユーザーが決める。外すなら足した行を消して保存する(`using` の行は残してよい)。

## M7 と違って見えるもの(知っている違い)

`docs/daily-use.md` の「M8 の版に移るとき」に一覧がある。主なもの:

- expo のクリックは放した時に開く(押した時でない)。押したまま 8 px より大きく動かすと持ち上げになる。
- 文字の影は CPU でマスクを作る(題 1 つで約 1 ms)。題が変わる間に影が数フレーム消えうる。1 辺 8192 px か 4 M 画素を越える影は描かない(`text_shadows_dropped` に数える)。
- 動くカーソルの絵は別のスレッドで描くので、押した見た目は 1 フレーム遅れる。カーソルを別に渡す形の画面の録画(metadata)には、ポリシーのカーソルは入らない。
- M7 へ戻した直後の約 1 秒(ホストが宣言するまで)は非常用(5 の 1 つ目)。M8 に戻した直後の約 1 秒は、expo のドラッグで送れない(5 の 3 つ目)。
- SDK 5 の API(`TextShadow`、`CursorLive` など)を使う自分のソースは M7 で組めず、前に組めたものか組み込みの既定のポリシーで動く。

## 手触りで見てほしい値(R で凍らせる)

凍結の表 7 章の 5 の値は、S13 の手触りの後、R で凍らせる(J-8408)。どれも契約の固定の値で、決めても `tier5.binpb` のバイトは変わらない:

- 傾きの不感帯: ポインタの向きは 1 秒に 60 px より遅いと前の向きを保つ(3 の「傾き」)。押した点からの向き(`Interaction.Press.Angle`。見本は使わない)は 4 px の内で保つ。止まりかけでリングが揺れるか、向きの追いが遅すぎるか。
- 持ち上げの距離: 8 論理 px。クリックのつもりで持ち上がってしまうか、持ち上げに力が要りすぎるか。

## 指揮に伝えること

- 入れたコミット(`install-session.sh --list` の current の行)。
- 1–5 のそれぞれ: 思ったとおり / 違った(何をしたら何が見えたか、時刻)。5 を回さなかったならそう書く。
- 違ったときは `~/.local/state/kokewm/logs/latest.log` の WARN と ERROR の行(窓のタイトルや打った文字は出ない)と、`kokectl effects status` と `kokectl debug ui` の出力。ホストの `does not compile` の行の後の診断は自分のソースの一部が入りうるので、見てから送る。
- 3 の静まった後の 2 回の `cursor_rasters` と、`kokectl debug frames` の出力ごとの最後のフレームの番号。
- 上の「手触りで見てほしい値」の 2 つの感じ(今のままでよい / もっと大きく / もっと小さく)。
- 上の知っている違いのほかに、M7 と違って気になったもの、重いと感じたところ(J-6105: 重さはそこから測る)。
- 戻したなら、そのことと理由。
