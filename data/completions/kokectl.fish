# SPDX-License-Identifier: GPL-3.0-or-later
# kokectl's completion for fish (`kokectl completions fish`, data/completions/kokectl.fish,
# for a directory of $fish_complete_path): kokectl itself tells what completes the word
# being typed.
function __kokectl_complete
    set -l words (commandline -opc)
    set -e words[1]
    set -l current (commandline -ct)
    kokectl __complete -- $words "$current" 2>/dev/null
end
complete -c kokectl -f -a '(__kokectl_complete)'
