# Tenebraetermy shell integration for bash.
#
# Add to the end of ~/.bashrc:
#     [ "$TERM_PROGRAM" = tenebraetermy ] && . /path/to/tenebraetermy/shell-integration/tenebraetermy.bash
#
# Marks prompts and commands (OSC 133) and reports the current folder (OSC 7), for jumping
# between prompts (Ctrl+Shift+Up/Down), copying the last command's output (Ctrl+Shift+G),
# "command finished" notifications and opening new tabs in the right folder.

[[ $- == *i* ]] || return 0
[[ -n $__tenebraetermy_loaded ]] && return 0
__tenebraetermy_loaded=1

# The folder as a file:// URL (bytes outside a safe set are percent-encoded).
__tenebraetermy_report_folder() {
    local LC_ALL=C path=$PWD out= c i
    # Git Bash / MSYS2 on Windows: report the Windows drive path (/C:/Users/...) so tab titles
    # and new tabs match native Windows paths.
    if [[ -n ${MSYSTEM:-} ]] && command -v cygpath >/dev/null 2>&1; then
        path=$(cygpath -m "$PWD" 2>/dev/null || printf '%s' "$PWD")
        [[ $path == /* ]] || path="/$path"
    fi
    for (( i = 0; i < ${#path}; i++ )); do
        c=${path:i:1}
        case $c in
            [A-Za-z0-9/._~:-]) out+=$c ;;
            *) printf -v c '%%%02X' "'$c"; out+=$c ;;
        esac
    done
    printf '\e]7;file://%s%s\a' "${TENEBRAETERMY_OSC7_HOST:-${HOSTNAME:-}}" "$out"
}

# First in PROMPT_COMMAND: the finished command's status.
__tenebraetermy_before_prompt() {
    local status=$?
    # A command ran if the DEBUG trap saw one, or (for commands run entirely in a subshell, which
    # the trap doesn't see) if the history moved on.
    if [[ -n $__tenebraetermy_history && $HISTCMD != "$__tenebraetermy_history" ]]; then
        __tenebraetermy_running=1
    fi
    if [[ -n $__tenebraetermy_running ]]; then
        printf '\e]133;D;%s\a' "$status"
        __tenebraetermy_running=
    fi
    return $status
}

# Last in PROMPT_COMMAND: the folder, and the prompt marks (added again if a prompt theme rewrote
# PS1 in the meantime).
__tenebraetermy_after_prompt() {
    local status=$?
    __tenebraetermy_report_folder
    if [[ $PS1 != *'133;A'* ]]; then
        PS1='\[\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]'
    fi
    __tenebraetermy_at_prompt=1
    __tenebraetermy_history=$HISTCMD
    return $status
}

# Runs before every command (DEBUG trap): the first one after a prompt is the user's command.
# PROMPT_COMMAND's own commands run after an empty line too; those don't count.
__tenebraetermy_debug() {
    local status=$?
    if [[ -n $__tenebraetermy_at_prompt ]]; then
        __tenebraetermy_at_prompt=
        if [[ $BASH_COMMAND != __tenebraetermy_before_prompt* ]]; then
            __tenebraetermy_running=1
        fi
    fi
    return $status
}

# PS0 is shown when a command starts.
PS0='\e]133;C\a'"$PS0"

# Keep a DEBUG trap that was already set (e.g. bash-preexec), after ours.
__tenebraetermy_previous_trap=$(trap -p DEBUG)
__tenebraetermy_previous_trap=${__tenebraetermy_previous_trap#trap -- }
__tenebraetermy_previous_trap=${__tenebraetermy_previous_trap% DEBUG}
eval "__tenebraetermy_previous_trap=${__tenebraetermy_previous_trap:-''}"
trap -- "__tenebraetermy_debug${__tenebraetermy_previous_trap:+; $__tenebraetermy_previous_trap}" DEBUG

if [[ "$(declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
    PROMPT_COMMAND=(__tenebraetermy_before_prompt "${PROMPT_COMMAND[@]}" __tenebraetermy_after_prompt)
else
    __tenebraetermy_pc=${PROMPT_COMMAND}
    __tenebraetermy_pc=${__tenebraetermy_pc#"${__tenebraetermy_pc%%[![:space:];]*}"}
    __tenebraetermy_pc=${__tenebraetermy_pc%"${__tenebraetermy_pc##*[![:space:];]}"}
    PROMPT_COMMAND="__tenebraetermy_before_prompt${__tenebraetermy_pc:+; $__tenebraetermy_pc}; __tenebraetermy_after_prompt"
    unset __tenebraetermy_pc
fi
