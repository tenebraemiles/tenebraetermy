# Tenebraetermy shell integration for fish (fish 4 marks its prompts by itself; this adds the
# folder and works with older versions too).
#
# Add to ~/.config/fish/config.fish:
#     test "$TERM_PROGRAM" = tenebraetermy; and source /path/to/tenebraetermy/shell-integration/tenebraetermy.fish

status is-interactive; or exit 0
set -q __tenebraetermy_loaded; and exit 0
set -g __tenebraetermy_loaded 1

function __tenebraetermy_folder --on-variable PWD
    set -l encoded (string replace -a '%2F' '/' -- (string escape --style=url -- $PWD))
    set -l host $hostname
    if set -q TENEBRAETERMY_OSC7_HOST; and test -n "$TENEBRAETERMY_OSC7_HOST"
        set host $TENEBRAETERMY_OSC7_HOST
    end
    printf '\e]7;file://%s%s\a' $host $encoded
end
__tenebraetermy_folder

# Fish 4.0+ emits OSC 133 marks natively; only install our hooks on fish < 4.
if string match -qr '^[123]\.' -- $FISH_VERSION
    function __tenebraetermy_preexec --on-event fish_preexec
        printf '\e]133;C\a'
    end

    function __tenebraetermy_postexec --on-event fish_postexec
        printf '\e]133;D;%s\a' $status
    end

    function __tenebraetermy_restore_status
        return $argv[1]
    end

    # Wrap the prompt in marks, preserving the command's exit status for the original prompt.
    if not functions -q __tenebraetermy_original_prompt
        functions -c fish_prompt __tenebraetermy_original_prompt
        function fish_prompt
            set -l last_status $status
            printf '\e]133;A\a'
            __tenebraetermy_restore_status $last_status
            __tenebraetermy_original_prompt
            printf '\e]133;B\a'
        end
    end
end
