# CP-M4-R1 の Codex の見直し(記録)

- ステータス: 記録(2026-10-15、直しの波と、M4 の polish と一緒の統合の時点)。束 S1–S4 の見直し、仕分け、直しの波(作業者 S3、S4)、統合(M4 の polish と一緒に、M5a の A0 の 7c355ff の上)と門まで。
- 範囲: ブランチ `m3` の bdf5e81..41dcbfd(M4 の波 5 と CP-M4-4 の直し: R1–R5、MIN、GATE、E2E、S8 の道具)。S8 の被験体(`target/session-s8`)と同じコミット。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m4-r1/S<n>.md`(と `.err`、`.exit`)、その仕分け(統合の指示に写したもの)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m4/r1-fix/red/<ID>/`)、patch(`target/m4/r1-fix/S3.patch`、`S4.patch`)、門のログ(`target/m4/r1-fix/S3-logs/`、`S4-logs/`)、統合のログ(`target/m4/r1-integ/`)。
- 判断: `docs/design/judgment-log.md` の 27 章(S3 は 27.1 の J-1386–J-1397、S4 は 27.2 の J-1398–J-1404、統合は 27.5 の J-1432 から)。
- 略: `core/` = `crates/kokewm-core/src/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: S1–S4 の 4 つの束(S1 は CP-M4-4 の直し R1–R5、S2 は GATE、S3 は MIN と E2E、S4 は S8 の道具)。4 つとも終了コード 0 で、1 回で完了した(再試行なし)。Codex は読むだけで、ビルド、試験、GPU の操作は何もしていない。
- **指摘**: Codex は 18 件(critical 2、major 15、minor 1)。仕分けの後は major 3、minor 15。判定は 18 件とも確か(各束の中に重複はない)。束をまたいで同じ欠陥が 2 組ある: S1-2 と S2-1(縮図の待ちの順)、S1-3 と S3-3(段 2 の適合の runner が部分の拒否を見ない)。重複を除くと 16 件。
- **確かな major**(3 件。**3 件とも閉じた**): S3-4(3 出力の負荷が計画の速さに届かなくても判定する)、S3-5(効果の途中のロストの e2e が注入の時に効果が走っていることを見ず、状態ごとのロスト 100 回と台帳の比べもない)、S4-3(S8 の事前の検査が記録の長さを見ず、1 時間の soak や 1 秒の負荷で門が通る)。S4-3 と同じ波で CP-M4-4 の R5-3(判じるもののない soak が通る)も閉じた。
- **minor**(重複を除いて 13 件): どれも後に回した(4 章)。S4-2(S8-2 の抜け方の `pkill`)はユーザーの手で行う抜け方を変えるので、ユーザーに聞く。
- **今の製品で表に出るもの**: どれもない。S3-4、S4-3 は S8 の門の判定、S3-5 は試験の穴。minor のうち製品に届くのは S1-1、S2-1(= S1-2)、S2-2、S2-3、S2-4 で、どれも窓が狭いか、次の入力で戻る。
- **S8 との関係**: S8 の被験体は 41dcbfd のまま(`target/session-s8`)。この直しは m4-plan 7.4 の R の材料で、S8 の道具の規則(長さ、負荷の有効さ)はその木の 41dcbfd の台本には入っていない(judgment-log J-1434)。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| S1 | CP-M4-4 の直し R1–R5 | gpt-6.1-sol、medium、fast | 376,910 | 0 / 3 / 0 | 0 / 0 / 3 | 3 / 0 / 0 / 0 |
| S2 | GATE(重い効果の門の残り、switcher の Alt+Tab の返し、expo の最初のフレーム) | gpt-6.1-sol、medium | 184,605 | 0 / 4 / 0 | 0 / 0 / 4 | 4 / 0 / 0 / 0 |
| S3 | MIN(CP-M4-3 の minor と時々落ちる試験)、E2E(e2e と段 2 の適合のベクトル) | gpt-6.1-sol、medium、fast | 236,589 | 0 / 5 / 0 | 0 / 2 / 3 | 5 / 0 / 0 / 0 |
| S4 | S8 の道具(`effects-run.sh`、`tty-run.sh` の S8、`capped.sh --unit`、`tty_report::s8`) | gpt-6.1-sol、medium、fast | 132,119 | 2 / 3 / 1 | 0 / 1 / 5 | 6 / 0 / 0 / 0 |
| 計 | — | — | 930,223 | 2 / 15 / 1 | 0 / 3 / 15 | 18 / 0 / 0 / 0 |

束をまたぐ重なり(統合で見た。J-1435): S1-2 = S2-1(`drawing_order` が待った窓の中で元の並びを使い、13 枚目から番が来ない)、S1-3 = S3-3(`accept` が `refused_parts`、各命令の `refused()`、Manage の `refused()` を見ない。S3-3 の仕分けの訂正のとおり、命令ごとの `refused()` も見る)。上の表の数は束ごとの仕分けのまま。

## 2. 仕分けの規則

CP-M4-4 の記録(`docs/design/cp-m4-4-review.md`)の 2 章と同じ。どの指摘も 41dcbfd のコード(`git show 41dcbfd:<path>`)で機構を確かめた。重さは今の製品で届くか、起きる時間の窓と見え方で決めた(300 ms の窓の中の一時的な跳びと試験の穴は minor。R2-4、R2-5、R1-4、R3-4、R5-6 と同じ)。S8 の門の判定を誤らせるもの(S3-4、S4-3)と、計画の受け入れの条件が試験で証明されていないもの(S3-5)は major のままにした。cp-m4-1〜4 の見直しと、m4-plan の 2026-10-15 の記録の残りに重なる指摘はない(S1-1 は R1-1 と R2-5 の近くだが経路が違う。S1-2 は J-1278 の直しが不完全だという新しい指摘。S4-3 は R5-3 と近いが別の欠陥: R5-3 は試験の判定、S4-3 は事前の検査が記録を選ぶこと)。ユーザーが決めたことを変える直しは S4-2 だけ(ユーザーが手で行う抜け方の形)。

## 3. 各束の仕分けの表

### 3.1 S1(CP-M4-4 の直し R1–R5。bdf5e81..41dcbfd)

Codex は exit 0 で 1 回で完了した(gpt-6.1-sol、medium、fast、376,910 トークン、読むだけ)。Codex の重さは 0 / 3 / 0 で、仕分けの後は 0 / 0 / 3(critical / major / minor)。判定は確か 3、推測 0、取り下げ 0、重複 0。3 件とも 41dcbfd のコードで機構を確かめた。重さは CP-M4-4 の規則(今の製品で届くか、起きる時間の窓、見え方。300 ms の窓の中の一時的な跳びと、試験の穴は minor)に合わせて、3 件とも minor に下げた。cp-m4-1〜4 と m4-plan の 2026-10-15 の記録の残りに重なるものはない。

| ID | Codex | 判定 | 重さ | 要点 | 直し(試験を先に) | ユーザー判断 |
|---|---|---|---|---|---|---|
| S1-1 | major | 確か | minor(下げた) | crossfade の画像が解ける間、`window_elements` は `crossfade_window_elements`(平面 1 枚)を選び、`visual.mesh` と `squeeze` を無視する。揺れの残る窓の grid 配置や、crossfade の途中の最小化で、網が平らになり、終わりで跳ぶ。`drawn_windows` は描かない網の使用も数える。起きるのは 300 ms の窓の中の一時的な跳び(R2-4、R2-5 と同じ扱い) | L3: 揺れている窓を crossfade つきの Place で動かす場合と、crossfade の途中の最小化で、シーンが Mesh を描き Picture の crossfade 面を描かないこと、4 隅が effect_map と一致すること。L2: その間の使用は Wobbly / Squeezimize だけ。直し: 網か squeeze があれば crossfade より網を勝たせ、Crossfade はそのとき記録しない。網の上での旧と新の混合(Codex 案の一時層)は R2-5 の新しい描画の道と一緒に後に回し、J と ADR-027 に記録する | 不要 |
| S1-2 | major | 確か | minor(下げた) | `drawing_order` は待った窓を真偽値で先にするだけで、待った窓の中は元の並び。13 枚以上が見えて毎フレーム変わると、6 枚の限りで後ろの窓に番がずっと来ない(手で追って確認: 12 番が永久に待つ)。J-1278 と ADR-027 の『どの窓も 2 フレームに 1 度』は 12 枚までしか成り立たない。条件はまれで、Escape で戻る | L0: turns に待ちの順位を渡し、13 枚と 20 枚が全部見えて毎フレーム変わる場合に ceil(N/6) フレーム以内に全員の番が来ること(今は赤)。L3: 13 枚で 3 フレーム以上回し、各窓の縮図の revision が変わったこと。直し: 鍵を (!shows_in, 待ちの列の位置, i) にする(FIFO)。ADR-027 と J-1278 の記述を直して新しい J に記録する。直しは小さいので次の波で閉じることを勧める | 不要 |
| S1-3 | major | 確か | minor(下げた) | 段 2 の適合の runner の `accept` は `Bundle.refused`(丸ごとの拒否)だけを見る。`refused_parts`、各命令の `Checked::refused()`、Manage の `Checked::refused()` を見ないので、重複 group や不正な animation spec が一部拒まれても適合が通る。製品の欠陥ではなく試験の穴 | 自己試験: 重複 group の DeclareGroups、拒まれる animation spec、未知の group の Manage を返す偽の Subject で、適合の判定が失敗すること(今は通ることを先に見る)。直し: refused_parts、bundle.commands の refused()、manage の Ok の refused() がどれも空であることを確かめる。floating と C# のホストで緑のままであることを確かめ、赤になれば製品の欠陥として別に仕分ける | 不要 |

計: Codex 0 / 3 / 0 → 仕分けの後 0 / 0 / 3。読んだ範囲で、R1-1 の placement の物理への挟み込み、Bezier と Squeeze と SSD への写し、IME の Alt の離しの通知、cube と後処理の submit での数え方(GATE)には新しい欠陥は見つからなかった。Codex の結論もこれと同じ。

### 3.2 S2(GATE: 重い効果の門の残り、switcher の Alt+Tab の返し、expo の最初のフレーム)

Codex は exit 0 で終わった(gpt-6.1-sol、medium、184,605 トークン、読むだけ、41dcbfd が基準)。答えは途中で切れていない。stderr は MCP の接続の誤りと設定の警告だけ。指摘は 4 件(critical 0、major 4、minor 0)。4 件とも `git show 41dcbfd:<path>` で機構を確かめ、どれも事実だった(thumbnails.rs の turns / drawing_order、effects.rs の settled / effects_frames_settled、overview.rs の scene_overview / end_overview、switcher.rs の switcher_key、config.rs の follow_switcher_keys、post.rs の scene_post、visual.rs の effect_drawn、third_party/smithay の damage/mod.rs:525-534 の skipped)。仕分けでは 4 件とも minor に下げた。どれも起きる条件が狭いか(13 枚以上の可視の窓が 2 フレームごとに更新される、概観が開いている 2 秒の間に予算が trip する、静かな画面の最後のフレームで trip する、ビルドで最初の squeeze が丸ごと遮蔽される)、次の入力や Escape や Alt の離しで戻るから。ただし S2-1 は J-1278 と ADR-027 の GATE 追記 4 に書いた保証(「どの窓も 2 フレームに 1 度は番が来る」)を実際に破っており、直しは 1 行で済む。S2-2 と S2-3 は同じ口(settled が新しく戻した効果を State に返す)で一緒に直せる。S2-2 は CP-M4-4 の R3-2 と R3-3(開いている間の変化で `End::*` を足して終わらせる。M4 の polish で入れた)と同じ形の直し。S2-1 にある非可視の窓の飢餓は、J-1278 が意図して受け入れた(見える窓が先)ので欠陥に数えない。

| ID | Codex の重さ | 判定 | 仕分けの後 | 中身 | 直し(試験を先に) | ユーザーの決定 |
|---|---|---|---|---|---|---|
| S2-1 | major | 確か | minor(下げた) | 縮図の待ち順は「前に待ったか」の真偽だけで、同順位は元の順になる。可視の窓が 13 枚以上あり、どれも 2 フレーム以内ごとに変わると、窓 12 は 0–5 と同順位で永久に描かれない(F1 では 0–5、F2 では 6–11、F3 ではまた 0–5)。J-1278 と ADR-027 の GATE 追記 4 の「2 フレームに 1 度」は誤り。非可視の窓の後回しは J-1278 の設計どおり。条件が狭く、止めば戻るので下げた | L0 の turns で 13 枚を 6 フレーム回し、どの窓も 3 フレーム以内に番が来ること(今は落ちる)。L3 は 13 枚で、新しく描いた revision を記録する。直し: 並べる鍵を (!shows_in, waited の中の位置 or MAX) にして FIFO にする。J-1278 と ADR の文を ⌈n/6⌉ に改める。1 行なので次の直しの波に入れる | 不要 |
| S2-2 | major | 確か | minor(下げた) | 予算が expo か switcher を戻しても、開いている概観は閉じず、縮図の描き直しと入力の所有が続く。Alt を押したまま switcher が戻されると Config の表から Alt+Tab が消え、Tab で巡れなくなり、Alt を離すまでポリシーにも届かない。ロストの道には End::Rebuilt があるが、予算の道にはない。閉じる時間はユーザーが決め、2 秒の窓で trip するのは稀なので下げた | L2: 開いたまま越えを落ち着かせ、操作なしで Inactive、入力の所有なし、再描画あり、Activate なし。次のシーンで縮図を放すこと。Alt を押したままの switcher は選ばずに閉じ、続く Alt+Tab がポリシーの巡回になること。直し: End::EffectWithdrawn を足す。settled が戻した効果を返す。overview_effect が戻されたら asked=None、end_overview(cancel ではない)、その後に follow_switcher_keys。R3-2 と R3-3 の End と一緒に入れてよい。決定 12 の表に追記する | 不要 |
| S2-3 | major | 確か | minor(下げた) | 予算が zoom か fisheye を戻しても State に返さず、再描画も求めない。解除は次の scene_post なので、静かな画面で最後のフレームが trip すると、歪んだ画像が次の damage まで残り、status とずれる。trip の直前まで画面は動いていて、ポインタを動かせば消えるので下げた | L2: 定常の zoom で redraw を消費し、最後の settle で trip させる。入力なしで settle が全出力の damage を求めたこと。次のシーンで warp が None であること。直し: settled → Vec<Effect>、State が集めて空でなければ redraw_moved()(S2-2 と同じ口) | 不要 |
| S2-4 | major | 確か | minor(下げた) | 網などシーンの中の効果は、シーンを作る時の effect_drawn で used に数える。上の不透明な要素に丸ごと隠れて Smithay が skipped にした網も used になり、網の道を走らせずに proven になって印が消えうる(決定 13 の「パスを使った submit」に反する)。当たるのは実際には squeezimize の、ビルドで最初の使いが丸ごと遮蔽される場合だけ。オフスクリーンのパスは必ず走るので当たらない。そこで下げた | 後に回す(M5a の前の minor の波)。試験: 上の窓だけを更新し、隠した squeeze では 10 s の後も Trying で印が残ること。見える squeeze では proven になること。直し: EffectUses が候補の要素の Id を持ち、バックエンドが render_output の RenderElementStates を effects_submitted に渡して、rendered の要素がある効果だけを used にする | 不要 |

計: Codex 0 / 4 / 0 → 仕分けの後 0 / 0 / 4(critical / major / minor)。判定は確か 4、推測 0、取り下げ 0、重複 0(CP-M4-1 から 4、m4-plan の 2026-10-15 の残りと照らした。S2-2 は CP-M4-4 の R3-2 と R3-3 と直しの形が同じだが、別の欠陥)。直しの波に入れる勧め: S2-1(1 行)、S2-2 と S2-3(同じ口)。S2-4 は後に回す。

### 3.3 S3(CP-M4-3 の minor と不安定な試験の直し(MIN)、e2e と適合のベクトル(E2E))

Codex は exit 0 で 1 回で完了した(gpt-6.1-sol、medium、fast、236,589 tokens、読むだけ、41dcbfd。答えは 134 行で末尾に締めの段落があり、途中で切れた跡はない)。指摘は major 5、critical 0。5 件とも `git show 41dcbfd:<path>` で筋道を確かめた。判定は確か 5、推測 0、取り下げ 0、重複 0。仕分けの後は major 2(S3-4、S3-5)、minor 3(S3-1、S3-2、S3-3。どれも試験の穴か、今のベクトルが届かない潜在の偽の失敗で、製品の欠陥はない)。S3-3 は Codex の直しを訂正した: `bundle::check` は宣言の部分だけを `refused_parts` に集める。Place、SetState、SetMinimized、ActivateGroup の遷移の拒否は各 `commands[i].refused()` にしか残らないので、`refused_parts` を見るだけでは Codex が挙げた CROSSFADE の回帰を捕まえられない。S3-5 は範囲を広げた: 41dcbfd には wobbly、expo、vswitch のロストの L2 がなく、100 回の繰り返しも、台帳の基準との比べもない。2 つの競合の直し(activation の時刻の固定、FakePolicy の `shutdown(Both)`)が原因を除いているという Codex の判断には同意する。

| ID | Codex | 判定 | 重さ | 要点 | 直し(試験を先に) | ユーザー判断 |
|---|---|---|---|---|---|---|
| S3-1 | major | 確か | minor(下げた) | ハーネスの `sync_world` は、serial だけが違って何も送らないときも `self.world` を更新する。次の WorldDelta の base が、ホストの持たない serial になり、正しいホストは Resync してハーネスが panic する。製品の `remote.rs` の `send_world` は正しい。今のベクトルは serial 4 と 5 の world が続いているので、serial だけの場面が送る境目に来ない(about の主張が確かめられていない) | stage2-world-changes の serial 4 の後に press を挟む。check-cs で base=5 の Resync を赤として見る。直し: 送った枝の中でだけ `self.world` を更新する | 不要 |
| S3-2 | major | 確か | minor(下げた) | 段 2 の press は命令が受け入れられるかしか見ず、activateGroup は返事の種類しか見ない。grid の左半分と CROSSFADE、『両方が許す』が確かめられていない。grid の中身は GridTests が SDK の層で見ているが、host と wire を通した形は見ていない | vectors に `expectCommands`(ifBound の press)と `expectAllow` を足し、『manage だけが expect』の規則を改める。Rust と C# の両方で比べる。赤は作業木の写しの変異(grid が空を返す、AllowGroupSwitch が false) | 不要 |
| S3-3 | major | 確か(直しを訂正) | minor(下げた) | `accept` は命令ごとの `refused` しか見ず、部分的な拒否を通す。訂正: `bundle::check` は宣言の部分だけを `refused_parts` に集める。Place、SetState、SetMinimized、ActivateGroup の遷移の拒否は `commands[i].refused()` にしか残らないので、Codex の案では CROSSFADE の回帰を捕まえられない。Manage の `check::manage` の部分的な拒否も捨てている | stub の Subject 3 つ(不正な遷移の Place、重複した DeclareGroups、不正な open)で runner が panic することを赤として見る。直し: `refused_parts` と各 `commands[i].refused()` と manage の `refused()` が空であることを assert する | 不要 |
| S3-4 | major | 確か | major(そのまま) | 3 出力の負荷の判定は `TickPace` を使わない。tick が遅れると churn、動画、キャプチャが tick の数で間延びし、軽い負荷の上の p99 で合格になる。段ごとに負荷が違っても比べてしまう。grim の 4K のキャプチャを tick の thread で同期に回すので、既定の回でも遅れは起きうる(J-1243 は記録だけを採った) | effects_verdict の L0 で、tick が 95% 未満や段ごとの数の違いを『無効な計測』にすることを赤から書く。pace と段ごとの数を判定に渡し、failed と invalid を分ける。grim を tick の外へ出すか、壁時計で予定する。許容の幅を m4-plan 6.3 と load-soak.md に書き、J-1243 を改める | 不要 |
| S3-5 | major | 確か(範囲を広げた) | major(そのまま) | e2e のロストは、注入の時に効果が走っていることを確かめない(wobbly は見ない、ghost と crossfade は別の step で見るので終わりうる)。回ごとの検査は `gpu.devices==1` だけ。さらに m4-plan 2.1 の 8 が求める状態ごとのロストの L2 100 回と台帳の基準の比べがない。wobbly、expo、vswitch の L2 はなく、ほかの状態も 1 回きり。受け入れの条件が証明されていない | L2 で状態ごとに 100 回、走っていることを確かめる → 注入 → 作り直し → 回収 → 2.1 の 5 の規則で基準と同じ、を書く(赤は Fx::lose を飛ばす変異)。e2e は注入の直前に同じ step で走っていることを確かめ、回ごとに census を基準と比べる。J-1292 を改める | 不要 |

計: Codex 0 / 5 / 0 → 仕分けの後 0 / 2 / 3(critical / major / minor)。判定は確か 5、推測 0、取り下げ 0、重複 0。

### 3.4 S4(S8 の道具: `effects-run.sh`、`tty-run.sh` の S8、`capped.sh --unit`、`tty_report::s8`)

Codex は exit 0 で終わった(gpt-6.1-sol、fast、medium、132,119 トークン、読むだけ、何も回していない)。指摘は 6 件(critical 2、major 3、minor 1)。6 件とも `git show 41dcbfd:<path>` で、scripts/capped.sh、scripts/effects-run.sh、scripts/tty-run.sh(precheck_s8、s8_record、config_digest、write_artifacts、ways_out)、tty_report/s8.rs、headless_effects.rs と m4-plan、judgment-log(J-1244–J-1246、J-1300–J-1304)、cp-m4-4-review(R5-3、R5-4)、m2-codex-review 4 章の重さの尺度で確かめた。6 件とも確か。仕分けの後は major 1(S4-3)、minor 5。Codex の重さから変えたもの: S4-1 は critical→minor(事前の検査と起動の間の数秒で systemd のユーザーのマネージャが答えなくなる場合だけ。普段の使い方では起きない)。S4-2 は critical→minor(名前で止めるのはユーザーが手で打つ非常時の抜け方。m4-plan 7.0 で「抜け方は M2 と同じ(S8-2 は U4 の手順書 5 章の形)」と決めたもの。他の kokewm と同時に動くのは、ユーザーのセッション中は GPU 試験と e2e を回さない規則を破ったときだけ)。S4-4 は major→minor(設定の一部が読めないときだけ。設定の sha256 は記録用で、どの判定とも照合しない)。S4-5 は major→minor(同じ種類の回を同じ秒に 2 度始めたときだけ)。重複: なし。S4-1 は J-1244 の判断(capped.sh は scope なしで続け、事前の検査で 75 を返す)に残っていた穴。m4-plan の 2026-10-15 の記録の開いた項(本物の systemd の scope はまだ stand-in でしか試していない)とは別の話。user_decision は S4-2 だけに付けた(ユーザーが手で行う抜け方を変えるため)。

| ID | Codex の重さ | 判定 | 重さ(変えた理由) | 中身 | 直し(試験を先に) | ユーザーの判断 |
|---|---|---|---|---|---|---|
| S4-1 | critical | 確か | minor(下げた。事前の検査と起動の間の数秒で systemd のユーザーのマネージャが答えなくなるときだけ) | `capped.sh --unit` は、マネージャが答えないと scope も memory cap もなしで exec する。effects-run の検査と起動の間の競合で、止めが空振りする(J-1244 の穴) | 赤: systemd-run の stand-in を 1 回目だけ成功にし、GPU の stand-in が始まらないことを見る。直し: --unit があるときは 75 で断る。capped.sh の注と J-1244 を改める | — |
| S4-2 | critical | 確か | minor(下げた。ユーザーが手で打つ非常時の抜け方で、m4-plan 7.0 が「M2 と同じ(U4 の 5 章の形)」と決めたもの。他の kokewm と同時に動くのは、セッション中は GPU 試験と e2e を回さない規則を破ったときだけ) | S8-2 の抜け方の `pkill -TERM -x kokewm`(-KILL)は、この回の PID に限らない | 案: 抜け方の先頭を、この回の kokewm.pid の絶対パスでの `kill -TERM` にし、pkill は最後の手として残す。赤: s8-2 の dry run の文にその絶対パスが出ること | 要(U4 の抜け方の形を変える) |
| S4-3 | major | 確か | major(そのまま。試しの短い soak や負荷だけで S8 の門が誤って通る) | 記録に回の長さがない。s8_record は build-id と result しか見ないので、`soak --hours 1` でも「8-hour soak passed」になる。load の `--secs 1` も同じ | 赤: tty_run_script/s8 で、soak_hours=1 の通った記録、parameters.txt のない記録では precheck_s8 が FAIL になること。effects_run_script で、記録に parameters.txt があること。直し: effects-run.sh が kind、load_phase_secs、soak_hours を書き、s8_record が soak 8 以上、load 120 以上の整数だけを選ぶ。R5-3(後回しの minor)も同じ波で閉じる | — |
| S4-4 | major | 確か | minor(下げた。設定の一部が読めないときだけ。設定の sha256 は記録用で、どの判定とも照合しない) | write_artifacts は値の取得の失敗を見ない。config_digest が失敗しても、一部の出力から作った正しい形の hash が残る。tty_report は config と commit の形を見ない | 赤: 設定に chmod 000 のファイルを置くと write_artifacts が失敗し、artifacts.txt が残らないこと。tty_report の L0 で、空や形の違う sha256 と commit を FAIL にすること。直し: 値を先に取って `\|\| return 1`、形を確かめ、.part に書いてから mv する | — |
| S4-5 | major | 確か | minor(下げた。同じ種類の回を同じ秒に 2 度始めたときだけ) | 記録と scope の名が秒単位の `$kind-$stamp` だけで、mkdir -p も断らない。2 つ目の回への signal が 1 つ目の scope を止め、結果も上書きされうる | 赤: date を固定する stand-in で 2 回始め、記録と scope が別になること。直し: `mktemp -d ...-XXXXXXXX` にし、scope の名をそこから作る。始めの時刻も記録する | — |
| S4-6 | minor | 確か | minor | --dry-run でも `systemd-run --user --scope true` が本物の一時的な scope を作り、「nothing started」と食い違う(害は文の食い違いだけ) | dry run では読むだけの `systemctl --user show -p Version` で判定を出す。試験: dry run で systemd-run の stand-in が呼ばれないこと。後回しでよい | — |

計: Codex 2 / 3 / 1 → 仕分けの後 0 / 1 / 5(critical / major / minor)。判定は確か 6、推測 0、取り下げ 0、重複 0。マージの前に直すのは S4-3。S4-1、S4-4、S4-5 は小さい(1–2 ファイル)ので同じ波で直してよい。S4-2 はユーザーに聞く。

## 4. 直し(試験を先に)

直しの波は確かな major の 3 件と、同じ波の CP-M4-4 の R5-3。どれも 0a233a2 の上の作業木で、赤を先に見てから直し、見直しの作業者が受け入れた(見直しは S3 で 1 つ直した)。

- **S3-4**(作業者 S3。J-1386、J-1387、J-1393、J-1397): 負荷は計画どおりだった回だけを判じる。e2e の crate の `effects_verdict` に `LoadPlan`、`LoadDone`、`load_valid`、`load_outcome`(`LoadOutcome::{Passed, Failed, Invalid}`)。段ごとに tick とキャプチャが計画の 95 % 以上、2 つの段の動画のフレーム、開く、最小化、閉じる、キャプチャの差が大きい方の 5 %(少なくとも 2)以下。満たさない回は `invalid`(`verdict.txt` の 1 行目)で、p99 と取りこぼしは判じない。grim は tick の thread の外へ(段の始めから 2 秒ごとの子。走っている間の番は飛ばして数え、10 秒を越えたら殺して落とす)。計画は `load_plan`(見直しの直し: 最初のキャプチャを段の始めに置き、2 分の段で 60 回。J-1397)。条件は m4-plan 6.3 と `target/m4/s8/load-soak.md`(git の外)。試験: L0 の判定の 3 本、`headless_effects::tests::a_phase_at_its_pace_does_its_whole_plan`、e2e `headless_effects_video_covers_dp2`。赤は `target/m4/r1-fix/red/S3-4-verdict/` と `S3-review-captures/`。
- **S3-5**(作業者 S3。J-1388–J-1392、J-1394–J-1396): L2 `app::headless::gpu_tests::losses` が 6 つの効果の状態(ghost、wobbly、開いた expo、vswitch の滑り、grid の crossfade、開いた cube)で 100 回ずつ、効果が走っていることを確かめ(fx の `Fx::under_way`、概観のモード、census)、注入し、作り直しと新しいデバイスのフレームを待ち、装置が 1 つで、効果をロストが終わらせたか自分で終え、静けさの census を testkit の `ledger`(2.1 の 5 の規則)で基準と比べる。製品の変更は 1 つ: `State::effects_device_lost` がロストの時に `effects at the loss ghosts=.. crossfades=.. wobbling=.. overview=..` を INFO で出す。e2e `nested_effects_device_lost` はその行で注入の瞬間に効果が途中だったことを見て、ならしの後の基準と各ロストの後の census を比べる(zap は 5 秒)。赤は `target/m4/r1-fix/red/S3-5-*`(L2 の赤は写しの作業木の変異。J-1394)。
- **S4-3 と R5-3**(作業者 S4。J-1398–J-1404): `scripts/effects-run.sh` は記録を作った直後に `parameters.txt`(`kind=`、負荷の `load_phase_secs=`、soak の `soak_hours=`)を書き、短い回は「S8 が数えない試し」と言う。`tty-run.sh` の `s8_run_length` が記録の種類と長さ(`^[1-9][0-9]{0,8}$`、負荷 120 秒以上、soak 8 時間以上)を見て、`s8_record` はそれを通った回だけを数える(`parameters.txt` のない古い形は数えない)。「newest:」の一覧は回ごとの長さか欠けを言う。R5-3: `soak_verdict` は判じるものがなければ失敗し、RSS が読めなければ panic、`verdict.txt` に長さと「S8 の 8 時間に満たない」(`soak_length`)。試験: `tty_run_script::s8`、`effects_run_script`、`effects_verdict` の L0。赤は `target/m4/r1-fix/red/S4-3/`、`R5-3/`。

## 5. 統合と門

M4 の polish(POL。CP-M4-4 の後に回した minor 14 件と開いた項。`docs/design/cp-m4-4-review.md` の 7 章)と一緒に、M5a の A0(7c355ff。Smithay 8a27023)の上に当てた(当てた順は S3、S4、POL。0a233a2 の上の patch を `git apply --3way` で)。衝突: S4 と POL が同じ R5-3 を別々に直していた(`effects_verdict.rs`、`headless_effects.rs`)。S4 の形を採り、POL の L0 も残した(J-1433)。`cp-m4-4-review.md` の 6 章は両方の注を残した。番号は judgment-log 27 章に割り直した(J-1432)。門の結果は judgment-log の J-1436 と m4-plan の 2026-10-15 の追記。

S8 との関係(J-1434): S8 の被験体は 41dcbfd(`target/session-s8`)のままで、この直しは 7.4 の R の材料。S8 はその木の台本で回るので、S4-3 の長さの検査と S3-4 の負荷の有効さの線は R のビルドから効く。41dcbfd の負荷の回では、tick の数と遅れ(`client-ticks.txt`)だけを手で読み、段の数の比べは R の回で行う(`target/m4/s8/load-soak.md` の段落を書き直した)。

## 6. 後に回したものと開いた項

- **minor**(重複を除いて 13 件。直さずに後に回した。M5a の前の minor の波か、使い手が来た時): S1-1(crossfade の間に網と squeeze が平らになる)、S1-2 = S2-1(縮図の待ちの順。J-1278 と ADR-027 の GATE 追記 4 の「2 フレームに 1 度」は 12 枚までしか成り立たない。1 行の直し)、S1-3 = S3-3(適合の runner の `accept` が部分の拒否を見ない)、S2-2(予算が戻した expo と switcher が開いたまま)、S2-3(予算が戻した zoom と fisheye が静かな画面に残る)、S2-4(丸ごと隠れた網も使ったと数える)、S3-1(ハーネスの `sync_world` の base)、S3-2(段 2 の press と activateGroup のベクトルの期待)、S4-1(`capped.sh --unit` がマネージャの答えないときに scope なしで続ける)、S4-2(S8-2 の抜け方の `pkill`。**ユーザーに聞く**)、S4-4(`write_artifacts` が値の取得の失敗を見ない)、S4-5(記録と scope の名が秒単位)、S4-6(dry run が本物の一時的な scope を作る)。勧め: S2-1、S2-2 と S2-3(同じ口)、S4-1、S4-4、S4-5 は小さいので次の直しの波で。S4-2 は 7.4 の S8-R の前にユーザーに聞く。
- **直しの作業者と見直しが残した開いた項**: S3-5 の L2 の変異の赤は「効果が終わった」の検査を証明し、台帳の伸びそのもの(新しいデバイスで回ごとに漏れる変異)は試していない。slide を狙う変異もない。e2e の `at_the_loss` の読み手の単体の試験は赤を別に見ていない。3 出力の負荷と soak は回していない(ユーザーの許しが要る)。段の span は終わりの grim の待ち(多くて 1 回)を含む。負荷の試験の判定は短い段を記録しない(soak だけが R5-3 の扱いを受けた)。
- **S8 の前に残るもの**: m4-plan の 2026-10-15 の追記(S8 のビルド 41dcbfd の全部の e2e は環境の道の長さで落ちた。負荷、soak、事前の検査)。

## 7. 後の直し(M5a の波 1。2026-10-15)

6 章で後に回した minor のうち、S2-1(= S1-2)、S2-2、S2-3、S4-1、S4-2、S4-4、S4-5 を、M5a の波 1 の作業者 FLK が 99ef3bd の上の作業木で試験を先に直した(赤は `target/m5a/wave1/red/FLK-minors/`。判断は judgment-log 29.5 の J-1550–J-1556)。

- **S2-1**(J-1550): 縮図の待ちは待ち始めた順(FIFO)。見える窓が毎フレーム変わる n 枚でも ⌈n/6⌉ フレームに 1 度は描く。L0 と L3。J-1278 と ADR-027 の GATE の追記 4 を改めた。
- **S2-2**(J-1551): 予算が見えているモードの効果(expo、switcher、cube)を戻したら `End::EffectWithdrawn` でその場で終わり、続いて switcher の鍵が持ち主を変える(Alt を押したままでも次の Tab はポリシーの巡回)。L2 3 本。決定 12 の表に追記した。
- **S2-3**(J-1552): 予算が効果を戻したら次のフレームを求める(zoom、fisheye の歪めた絵が静かな画面に残らない)。L2。
- **S4-1**(J-1553): `capped.sh --unit` はマネージャが答えないとき 75 で断る。J-1244 を改めた。
- **S4-2**(J-1556): S8-2 の抜け方は、その回の `kokewm.pid` の絶対パスでの `kill -TERM`(10 秒で `kill -KILL`)。名で止める文はない。dry run も S8-2 の抜け方を出す。`target/m4/s8/procedure.md` の 5 章(git の外)も改めた。**ユーザーの確かめは S8-R の前**(judgment-log の付録 A)。
- **S4-4**(J-1555): `write_artifacts` は commit と設定の sha256 を先に取って形を確かめ、`.part` から mv する(読めない設定のファイルで失敗し、記録を残さない)。tty_report も hash の形を見る。
- **S4-5**(J-1554): 記録は `mktemp -d <kind>-<UTC>-XXXXXXXX`、scope の名は記録の名から、始めの時刻は `started.txt`。

残る minor: S1-1、S1-3 = S3-3、S2-4、S3-1、S3-2、S4-6。
