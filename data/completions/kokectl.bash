# SPDX-License-Identifier: GPL-3.0-or-later
# kokectl's completion for bash (`kokectl completions bash`, data/completions/kokectl.bash):
# kokectl itself tells what completes the word being typed.
_kokectl() {
    mapfile -t COMPREPLY < <(kokectl __complete -- "${COMP_WORDS[@]:1:COMP_CWORD}" 2>/dev/null)
}
complete -o nosort -F _kokectl kokectl
