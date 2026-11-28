#!/usr/bin/env bash
# Usage: template-check.sh NUMBER; offline: template-check.sh --dry-run issue|pr < body.md
set -euo pipefail

search='I searched existing issues'
trap_box='I checked the boxes above without reading them'
agent_box='I am an AI agent, and this content was submitted without human review'
understand='I understand this change and answer for every line'
main='This branch is based on the current main'
gates="I ran the repository's gates and recorded the results in Verified"
commits='Each commit is one coherent change'

check_body() {
    jq -Rs --arg kind "$1" --arg search "$search" --arg trap "$trap_box" \
        --arg agent "$agent_box" --arg understand "$understand" --arg main "$main" \
        --arg gates "$gates" --arg commits "$commits" '
        def trim: gsub("^\\s+|\\s+$"; "");
        def boxes($text): [split("\n")[] |
            capture("^\\s*[-*] \\[(?<mark>[ x])\\] " + $text + "\\s*$"; "i") | .mark | ascii_downcase];
        def checked($text): boxes($text) | any(. == "x");
        def kept($text): boxes($text) | length > 0 and all(. == "x");
        gsub("\r\n"; "\n") |
        gsub("<!--[\\s\\S]*?-->"; "") |
        gsub("(?:^|\n)```[^\n]*\n[\\s\\S]*?\n```[^\n]*"; "") | . as $body |
        ([capture("(?:^|\n)### Human responsible\n(?<human>[\\s\\S]*?)(?:\n#{1,6} |\\z)"; "i") | .human][0]
            // "" | trim | ascii_downcase) as $human |
        [
            {test: checked($trap), message: "The unread-checkbox trap is checked."},
            {test: checked($agent), message: "The AI-agent box says there was no human review."},
            {test: ($kind == "issue" and ($human == "" or $human == "_no response_" or
                ($human | test("^@?your-name$|^your github username$")))),
                message: "Name the human responsible with a GitHub username."},
            {test: ($kind == "pr" and ([$understand, $main, $gates, $commits] |
                any(. as $box | $body | kept($box) | not))),
                message: "Keep and check all four required PR boxes."},
            {test: ($kind == "issue" and (kept($search) | not)),
                message: "Keep and check the existing-issue search box."}
        ] | map(select(.test) | .message)'
}

if [[ ${1:-} == --dry-run ]]; then
    [[ ${2:-} == issue || ${2:-} == pr ]] || exit 2
    check_body "$2"
    exit
fi

number=${1:?issue or pull request number}
repo="repos/${GITHUB_REPOSITORY:?}"
item=$(gh api "$repo/issues/$number")
if jq -e '.author_association as $association |
    .user.type == "Bot" or (["OWNER", "MEMBER", "COLLABORATOR"] | index($association)) != null' \
    <<< "$item" >/dev/null; then
    exit
fi
kind=$(jq -r 'if .pull_request then "pr" else "issue" end' <<< "$item")
failures=$(jq -r '.body // ""' <<< "$item" | check_body "$kind")
label=template-violation
marker='<!-- template-violation -->'
failed=$(jq length <<< "$failures")
labelled=$(jq --arg label "$label" 'any(.labels[]; .name == $label)' <<< "$item")
state=$(jq -r .state <<< "$item")
# Do not take ownership of a closure made by the author or a maintainer.
if [[ $state == closed && $labelled != true ]]; then
    exit
fi
if [[ $failed == 0 && ( ${GITHUB_EVENT_ACTION:-} != edited || $labelled != true ) ]]; then
    exit
fi

comment=$(gh api --paginate --slurp "$repo/issues/$number/comments" | jq --arg marker "$marker" \
    '[.[][] | select(.user.type == "Bot" and .user.login == "github-actions[bot]" and (.body | startswith($marker)))][0] // null')
if [[ $failed != 0 ]]; then
    message=$(jq -r --arg marker "$marker" '
        $marker + "\nFix these template violations; this item will reopen automatically once its body is fixed:\n" +
        (map("- " + .) | join("\n"))' <<< "$failures")
else
    message="$marker
Template violations fixed; reopened."
fi
if [[ $comment == null ]]; then
    gh api "$repo/issues/$number/comments" -f body="$message" --silent
elif [[ $(jq -r .body <<< "$comment") != "$message" ]]; then
    gh api "$repo/issues/comments/$(jq -r .id <<< "$comment")" -X PATCH -f body="$message" --silent
fi

if [[ $failed != 0 ]]; then
    if ! gh api "$repo/labels/$label" --silent; then
        gh label create "$label" --repo "$GITHUB_REPOSITORY" --color D93F0B \
            --description 'Issue or PR template needs correction' || gh api "$repo/labels/$label" --silent
    fi
    gh api "$repo/issues/$number/labels" -f "labels[]=$label" --silent
    if [[ $state == open ]]; then
        if [[ $kind == issue ]]; then
            gh issue close "$number" --repo "$GITHUB_REPOSITORY" --reason 'not planned'
        else
            gh pr close "$number" --repo "$GITHUB_REPOSITORY"
        fi
    fi
else
    if [[ $state == closed ]]; then
        gh "$kind" reopen "$number" --repo "$GITHUB_REPOSITORY"
    fi
    gh api "$repo/issues/$number/labels/$label" -X DELETE --silent
fi
