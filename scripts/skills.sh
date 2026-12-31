#!/bin/bash
# scripts/skills.sh COMMIT: writes both public copies of the skill, the plugin's and the listed one
# (skills.sh, ClawHub), from the skill that the app of that commit installs. Never edit them by hand.
set -euo pipefail
cd "$(dirname "$0")/.."
what='Use the real desktop apps on this computer and on every other Mac or Windows PC the user has linked, through the Zoop command line. One agent, many computers. Read a window as text, click by name, fill fields, press shortcuts, open pages in Chrome or Safari, copy files between computers, watch the user and repeat a job, test an app. Also works on somebody else'"'"'s computer with their permission. Use when a task needs an app on a screen here or on another computer, and has no API or file to use instead, or when the user mentions Zoop.'
need='> **`zoop` not found?** Ask the person to install the app from https://github.com/shubham909090/Zoop/releases/latest and run `npm i -g @zoophq/cli` (Node 22 or newer). Once is enough.'
page=$(git show "$1:skills/zoop/SKILL.md")
more=$(git show "$1:skills/zoop/more.md")
# After the title, a line for those who don't have Zoop yet.
page=$(NEED=$need awk '{print} /^# / && !done {print "\n" ENVIRON["NEED"]; done=1}' <<<"$page")
printf '%s\n' "$page" > plugins/zoop/skills/zoop/SKILL.md
WHAT=$what awk '/^description: / && !done {print "description: " ENVIRON["WHAT"]; done=1; next} {print}' <<<"$page" > skills/zoop/SKILL.md
for to in plugins/zoop/skills/zoop skills/zoop; do printf '%s\n' "$more" > "$to/more.md"; done
