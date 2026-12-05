# Tenebraetermy shell integration for fish (fish 4 marks its prompts by itself; this adds the
# folder and works with older versions too).
#
# Add to ~/.config/fish/config.fish:
#     test "$TERM_PROGRAM" = tenebraetermy; and source /path/to/tenebraetermy/shell-integration/tenebraetermy.fish

status is-interactive; or exit 0
set -q __tenebraetermy_loaded; and exit 0
set -g __tenebraetermy_loaded 1

function __tenebraetermy_folder --on-variable PWD
    printf '\e]7;file://%s%s\a' (hostname) (string escape --style=url -- $PWD)
end
__tenebraetermy_folder

function __tenebraetermy_preexec --on-event fish_preexec
    printf '\e]133;C\a'
end

function __tenebraetermy_postexec --on-event fish_postexec
    printf '\e]133;D;%s\a' $status
end

# Wrap the prompt in marks.
if not functions -q __tenebraetermy_original_prompt
    functions -c fish_prompt __tenebraetermy_original_prompt
    function fish_prompt
        printf '\e]133;A\a'
        __tenebraetermy_original_prompt
        printf '\e]133;B\a'
    end
end
