# Tenebraetermy shell integration for zsh.
#
# Add to the end of ~/.zshrc:
#     [[ $TERM_PROGRAM == tenebraetermy ]] && source /path/to/tenebraetermy/shell-integration/tenebraetermy.zsh
#
# Marks prompts and commands (OSC 133) and reports the current folder (OSC 7); see the bash
# version for what they're used for.

[[ -o interactive ]] || return 0
(( ${+__tenebraetermy_loaded} )) && return 0
typeset -g __tenebraetermy_loaded=1 __tenebraetermy_running=

autoload -Uz add-zsh-hook

__tenebraetermy_precmd() {
    local exit_status=$?
    if [[ -n $__tenebraetermy_running ]]; then
        print -n "\e]133;D;${exit_status}\a"
        __tenebraetermy_running=
    fi
    # The folder as a file:// URL.
    local LC_ALL=C url= c hex i
    for (( i = 1; i <= ${#PWD}; i++ )); do
        c=${PWD[i]}
        case $c in
            [A-Za-z0-9/._~-]) url+=$c ;;
            *) printf -v hex '%%%02X' "'$c"; url+=$hex ;;
        esac
    done
    print -n "\e]7;file://${TENEBRAETERMY_OSC7_HOST:-${HOST}}${url}\a"
    # The prompt marks (again, if a prompt theme rewrote PS1).
    if [[ $PS1 != *'133;A'* ]]; then
        PS1=$'%{\e]133;A\a%\}'"$PS1"$'%{\e]133;B\a%\}'
    fi
}

__tenebraetermy_preexec() {
    __tenebraetermy_running=1
    print -n "\e]133;C\a"
}

add-zsh-hook precmd __tenebraetermy_precmd
add-zsh-hook preexec __tenebraetermy_preexec
