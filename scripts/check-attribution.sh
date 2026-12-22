#!/usr/bin/env bash
# Commits here are credited to people. This rejects commits that credit a tool instead: a tool as
# author, committer or co-author, a "generated with" line, or a link to a tool session.
#
# Naming a tool is fine. ReclaimFS detects the caches of these same tools, so commit messages mention
# them all the time. Only text that gives a tool credit for the commit is rejected.
#
#   scripts/check-attribution.sh message <file>    a message being written, plus the current identity
#   scripts/check-attribution.sh range <revs>...   existing commits, selected the way `git log` does
#
# Exit status: 0 clean, 1 attribution found, 2 wrong usage or git failed.
# When you change a pattern, add a case to scripts/test-check-attribution.sh.
set -uo pipefail
export LC_ALL=C # bytes, so a message in any encoding is still checked
shopt -s nocasematch

# --- What counts as a tool ----------------------------------------------------------------------------

# Product names that never appear inside a person's name.
product='claude[ -]?code|claude[ -](opus|sonnet|haiku|fable|instant|agent|ai|bot|v?[0-9][0-9.]*)'
product+='|(github[ -]?)?copilot|chat[ -]?gpt|gpt-?[0-9][0-9a-z.]*|codex|windsurf|codeium|opencode|openhands'
product+='|cursor[ -]?(agent|ai|bot|composer)|gemini[ -](cli|code|pro|flash|ultra|agent|ai|[0-9][0-9.]*)'
product+='|devin[ -]ai|coderabbit(ai)?|deepseek|qwen[0-9a-z.-]*|llm|(ai|llm|coding)[ -](assistant|agent|bot|model|tool)'

# Names that are a tool only when nothing else is in the name ("Jane Doe (OpenAI)" is a person).
product_alone='cursor|gemini|openai|anthropic|aider( ?\(.*\))?|crush|cascade'

# Tools that share a first name or nickname with people. The address decides.
also_a_person='claude|devin|jules|junie|kiro|amp|goose'

# Addresses that tools commit with. A person working at one of these companies has another local part.
role='no-?reply|agent|bot|ai|assistant'
vendor='anthropic\.com|claude\.(ai|com)|openai\.com|chatgpt\.com|cursor\.(com|sh)|windsurf\.com|codeium\.com'
vendor+='|aider\.chat|ampcode\.com|opencode\.ai|charm\.land|warp\.dev|devin\.ai|cognition\.ai|factory\.ai|kiro\.dev'
tool_address="^(${role}|${also_a_person}|codex|chatgpt|cursor(agent)?|windsurf|cascade|aider|opencode|crush|warp|droid)([+-][^@]*)?@(${vendor})\$"
tool_address+='|^([0-9]+\+)?(claude|copilot|cursoragent)@users\.noreply\.github\.com$'
tool_address+='|^copilot@(github|microsoft)\.com$|^gemini[^@]*@google\.com$|^junie@jetbrains\.com$|^qwen[^@]*@alibabacloud\.com$'

# GitHub Apps. Ordinary automation such as dependabot[bot] is not in this list and stays allowed.
tool_app='(claude|copilot|codex|chatgpt|gpt-engineer|cursor|windsurf|devin-ai|jules|gemini|coderabbit|sweep-ai'
tool_app+='|lovable|openhands|factory-droid|opencode|kiro|qwen|aider|amp-code)[a-z0-9-]*\[bot\]'

is_tool() { # <name> <address, may be empty>
  local name=$1 address=$2
  [[ $address =~ $tool_address || $name =~ $tool_app || $address =~ $tool_app ]] && return 0
  [[ $name =~ (^|[^[:alnum:]])($product)([^[:alnum:]]|$) || $name =~ \(aider\) ]] && return 0
  [[ $name =~ ^[^[:alnum:]]*($product_alone)[^[:alnum:]]*$ ]] && return 0
  [[ $name =~ ^[^[:alnum:]]*($also_a_person)[^[:alnum:]]*$ && $address =~ ^($role)@ ]]
}

# --- What counts as credit in a message ---------------------------------------------------------------

author_trailer='^((co-)?(authored|developed)|assisted|generated|created|written|made|built|produced|powered|implemented|coded)-(by|with|using):'
helper_trailer='^(signed-off|reviewed|tested|reported|suggested|acked|helped)-by:'
name_and_address='^(.*)<([^<>]*)>[[:space:]]*$'

tool_trailer='^((claude|codex|cursor|copilot|amp|devin|jules|gemini|opencode)(-code)?-(session|thread|task|chat|conversation)(-(id|url|link))?'
tool_trailer+='|agent-(session|logs)(-(id|url))?|ai-(assisted|generated|authored|model|agent|tool)(-by)?|replit-commit-[a-z-]+):[[:space:]]*[^[:space:]]'

# A whole line that says who made the commit. Lines with more words after the tool are ordinary prose.
subject='((this|the|all) )?((entire )?(commit|changes?|patch|code|pull request|pr|message|work)( (message|was|were|is|are|has been|have been))* )?([a-z]+ly )?'
verb='(co-?|pair[ -]|vibe[ -]|ai[ -])?(generated|created|made|written|authored|built|produced|coded|developed|implemented|drafted|programmed|assisted)'
edition='([ -](code|cli|agent|ai|chat|composer|opus|sonnet|haiku|fable|pro|flash|max|mini|codex|v?[0-9][0-9a-z.]*))*'
credit_line="^[^[:alnum:]]*${subject}${verb} (entirely |partly |fully |in part )?(with|by|using|via):?( the)?( (help|assistance) (of|from))? "
credit_line+="\\[?(an? |the )?(${product}|${product_alone}|claude|ai|llm)${edition}\\]?( ?[(<][^()<>]*[)>])*[[:punct:][:space:]]*\$"

# Anywhere in a line, because tools also write "Session: <link>".
session_link='https?://(claude\.ai/(code|chat|share)/|chatgpt\.com/(codex|c|share)/|ampcode\.com/threads/'
session_link+='|app\.devin\.ai/sessions/|jules\.google\.com/(task|session)/|cursor\.com/(agents|background-agent))'

starts_lowercase() {
  local result
  shopt -u nocasematch
  [[ $1 =~ ^[[:space:]]*[a-z] ]]
  result=$?
  shopt -s nocasematch
  return "$result"
}

# --- Checks -------------------------------------------------------------------------------------------

found=0
where=''

report() { # <problem> <text>
  found=$((found + 1))
  printf '  %s%s: %s\n' "$where" "$1" "$2" >&2
}

check_identity() { # <author|committer> <name> <address>
  if is_tool "$2" "$3"; then report "$1 is a tool" "$2 <$3>"; fi
}

check_message() { # message on stdin
  local line previous='' number=0 name address
  while IFS= read -r line || [[ -n $line ]]; do
    line=${line%$'\r'}
    number=$((number + 1))
    if [[ $line =~ $author_trailer || $line =~ $helper_trailer ]]; then
      name=${line#*:} address=''
      if [[ $name =~ $name_and_address ]]; then name=${BASH_REMATCH[1]} address=${BASH_REMATCH[2]}; fi
      if is_tool "$name" "$address"; then
        report 'credits a tool' "$line"
      elif [[ -z $address && $line =~ $author_trailer && $name =~ ^[^[:alnum:]]*($also_a_person)[^[:alnum:]]*$ ]]; then
        # A person who co-authored has an address, so a bare "Co-authored-by: Claude" is the tool.
        report 'credits a tool' "$line"
      fi
    elif [[ $number -gt 1 && $line =~ $tool_trailer || $line =~ $session_link ]]; then
      report 'links to a tool session' "$line"
    elif [[ $line =~ $credit_line ]]; then
      # List items, indented examples and the heading of a list describe something, and so does a sentence
      # wrapped onto this line.
      if [[ $line =~ ^[[:space:]]*[-*+][[:space:]] || $line =~ ^(\ \ \ \ |$'\t') || $line =~ :[[:space:]]*$ ]]; then :
      elif [[ $previous =~ [^[:space:]] ]] && starts_lowercase "$line"; then :
      else report 'credits a tool' "$line"; fi
    fi
    previous=$line
  done
}

check_commit() { # `git log` record on stdin: hash, author, committer, then the message
  local hash author author_address committer committer_address
  IFS= read -r hash
  IFS= read -r author
  IFS= read -r author_address
  IFS= read -r committer
  IFS= read -r committer_address
  where="$hash  "
  check_identity author "$author" "$author_address"
  if [[ $committer != "$author" || $committer_address != "$author_address" ]]; then
    check_identity committer "$committer" "$committer_address"
  fi
  check_message
}

usage() {
  echo 'usage: check-attribution.sh message <file> | range <revs>...' >&2
  exit 2
}

[[ $# -ge 2 ]] || usage
mode=$1
shift
case $mode in
  message)
    [[ -r $1 ]] || { echo "check-attribution: cannot read $1" >&2; exit 2; }
    # Leave out what git drops: the diff that `git commit --verbose` appends, and comment lines.
    text=$(sed '/^[^ ]* -\{24\} >8 -\{24\}$/,$d' "$1" | git stripspace --strip-comments) || exit 2
    check_message <<<"$text"
    for role_name in author committer; do
      variable=GIT_AUTHOR_IDENT
      [[ $role_name == committer ]] && variable=GIT_COMMITTER_IDENT
      # Without a configured identity git refuses the commit by itself.
      identity=$(git var "$variable" 2>/dev/null) || continue
      [[ ${identity% * *} =~ $name_and_address ]] && check_identity "$role_name" "${BASH_REMATCH[1]% }" "${BASH_REMATCH[2]}"
    done
    ;;
  range)
    count=$(git rev-list --count "$@" --) || exit 2
    while IFS= read -r -d '' record; do
      check_commit <<<"$record"
    done < <(git log -z --format='%h%n%an%n%ae%n%cn%n%ce%n%B' "$@" --)
    if [[ $found -eq 0 ]]; then echo "No tool attribution in $count commit(s)."; fi
    ;;
  *) usage ;;
esac

if [[ $found -gt 0 ]]; then
  {
    echo
    echo 'Commits here are credited to people only. Remove the lines above from the message.'
    echo 'For a wrong author or committer: git commit --amend --reset-author'
    echo 'The rule and its limits: CONTRIBUTING.md, section "Commits".'
  } >&2
  exit 1
fi
