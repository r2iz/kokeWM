<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M7 の S12 のチェックリスト(1 回の短いセッション)

M7 の版を普段使いに入れて、短く(30 分ほど)確かめるための紙(m7-plan 6 章の S12、judgment-log 115.9 の J-7768。F の scout-plan 6 章の形。2026-11-16、CP-M7-R で 3 と終わりの 10 秒を直した: judgment-log 116.16 の J-7909)。どれも見るだけで、試験の記録はとらない。おかしいと思ったら、そこで止めて戻してよい。

- 状態: **閉じた**(2026-11-20、M7 のマージの答え。judgment-log 121.10 の J-8272、J-8273): 1–3 は済み。4 は普段使いで済んだとした(問いの Q34 の (a))。5 は e2e `nested_effects_reload::nested_hot_reload_effects` に任せた(Q35 の (a)。門で毎回通る)。6(任意)は回していない。下は記録として残す。

## 入れ方と戻し方(ユーザーが打つ)

入れるのも戻すのもユーザーの手で打つ(エージェントは `install-session.sh` を回さない)。リポジトリの根から:

```sh
scripts/install-session.sh --commit <M7 のコミット> --dry-run   # 何をするかだけを出す
scripts/install-session.sh --commit <M7 のコミット>             # M7 の版を入れる(次のログインから)
scripts/install-session.sh --list                              # current と previous を見る
scripts/install-session.sh --rollback                          # 前の版(m3)に戻す(次のログインから)
```

- `<M7 のコミット>` は指揮が伝える、関門が緑のコミット(枝 `m7` の先)。
- 入れた版は**次のログイン**から動く。動いているセッションは始めた版のまま。
- 戻すと `current` と `previous` が入れ替わる。もう一度 `--rollback` で M7 に戻る(または `--commit` でもう一度)。
- 最初のログインの前に `~/.config/kokewm/config.toml` の `[policy] host` がないことを見る(`docs/daily-use.md` の「自分の設定に要るもの」の 2)。
- ログは `~/.local/state/kokewm/logs/latest.log`。

## 確かめ(6 つ)

1. **効果の源**(M7 での最初のログイン): 端末で `kokectl effects status`。各出力の `effects from:` の行が `declared` で、`declared copy:` の行に写しの書きの数が出る。`overview modes from:` も `declared` で、4 つのモード(expo、cube、switcher、fast-switcher)が並ぶ。頭の行が `trial markers: on (build …)` で、効果の表の `zap` の行の trial が `untried` なことも見ておく(3 で使う)。
2. **最初の開き**(同じ最初のログイン): ログインのすぐ後(約 1 秒、ポリシーのホストが宣言するまで)に開いた窓は、アニメーションなしでその場に開く(早すぎて見逃してもよい)。その後に開く窓は zoom で開く。**この時点では窓を閉じない、最小化しない、引かない、Alt+Tab も Super+E も押さない**(3 のため)。
3. **止めて起動しても隔離されない**(同じ最初のログインの終わりに): 窓をいくつか開いたまま Mod+Shift+E を 2 秒以内に 2 回で終わり、またログインする。`kokectl effects status` の `zap` の行が `untried` のまま(`quarantined` でない)で、どの行にも `quarantined` が出ない。もし終わる前に `zap` がもう `proven` か `trying` だった(先に窓を閉じた)なら、この項は確かめられないので、そう伝える(CP-M7-R の CXR5-3)。
4. **揺れと概観と閉じ**(3 の後のログイン): 写しがあるので最初の窓から zoom で開く。窓を閉じると zap、最小化は squeezimize。窓を引くと揺れ、放すと静まる。Super+E で expo が開き、矢印と Return で選べる。Alt+Ctrl と左のボタンで引くと cube。Alt+Tab で切り替えの画面、Alt+Escape で速い切り替え。どれも Alt を放すと選んだ窓に移る。
5. **保存がその場で効く**: `~/.config/kokewm/policy/Default.cs` の `return policy.Build();` の前に 1 行 `policy.Animate(AnimationTrigger.Open, Transition.Zoom(TimeSpan.FromMilliseconds(1500)));` を足して保存する。1 秒ほどで、次に開く窓がゆっくり(1.5 秒)開く。次にわざと壊して保存する: **いま足した行の末の `;` だけ**を消す。窓の開きは 1.5 秒のまま変わらず、効果も消えない(ログにホストの「does not compile」の行)。終わったら足した行をまるごと消して保存し、元の開きに戻ることを見る(CP-M7-R の CXR5-4)。
6. **(任意)m3 へ戻ってまた M7 へ**: `--rollback` でログインし直し、m3(M6)が今までどおり動く(効果がその場になったままでない、飾りもいつもどおり)ことを見て、もう一度 `--rollback` で M7 に戻る。M7 は戻る前の写しから始まり、1 と 2 の後半のとおり動く。

- **ログアウトの前に**(どの回も): 重い効果(閉じの zap、最小化、揺れ、expo、cube、Alt+Tab、Alt+Escape)を最後に見せてから**少なくとも 10 秒待つ**。新しい版で初めて見せた効果は 10 秒の試しの間にあり、その間に終えると次のログインで `quarantined` になる(Alt+Tab はポリシーの順に、窓は揺れず、閉じはその場に)。なったら名なしの `kokectl effects reset` で戻り、そのことを伝える(CP-M7-R の AU-S-2。`docs/daily-use.md` の「終わり方と効果の隔離」)。

## M6 と違って見えるもの(知っている違い)

`docs/daily-use.md` の「M7 の版に移るとき」に一覧がある。主なもの:

- 揺れは大きさ変えでも揺れ、とても速い投げでは網が窓から 2,048 px より外に出ない。
- expo の数字のキーは群を選ぶだけで閉じない(Return か space かクリックで開く)。Super を一度放してから Super と矢印を押しても動かない。
- expo の閉じの寄せが高々 1 フレーム遅れる、取り消しで見せていたタイルが明るめ、開く途中でポインタを動かすと寄せの先も移る。
- Alt+Tab の暗い背景は最初から 0.4 の濃さ。開いている間に開いた窓も巡りに入る。窓が 1 つの速い切り替えはほかを薄くしない。
- cube は群が 1 つでも開く。開ききる前に放すと閉じの傾きが少し違う。
- ドラッグと wheel の後の動き出しは次のフレームから(高々 1 リフレッシュ)。

## 指揮に伝えること

- 入れたコミット(`install-session.sh --list` の current の行)。
- 1–6 のそれぞれ: 思ったとおり / 違った(何をしたら何が見えたか、時刻)。
- 違ったときは `~/.local/state/kokewm/logs/latest.log` の WARN と ERROR の行(窓のタイトルや打った文字は出ない)と、`kokectl effects status` の出力。5 は段のないホストの行「… does not compile; the one that runs goes on:」とその後の診断の行も(自分の源の一部が入りうるので、見てから送る。CP-M7-R の CXR5-5)。
- 上の知っている違いのほかに、M6 と違って気になったもの、重いと感じたところ(J-6105: 重さはそこから測る)。
- 戻したなら、そのことと理由。
