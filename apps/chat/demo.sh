#!/bin/bash
# Conversations that nobody has, to look at the window without `byo-messages`
#
#   cargo run -p byo-orchestrator, with this as a process called “messages” instead of byo-messages, next to byo-chat
#
#   demo.sh        a few people and groups
#   demo.sh new    people, but no messages yet
#   demo.sh empty  nobody
#
# See services/messages/MESSAGES.md.

send() {
  printf '\e_B %s \e\\' "$1"
}

now=$(date +%s)
ago() { echo $((now - $1 * 60)); }

# A picture of ours, wherever this is
root=$(cd "$(dirname "$0")/../.." && pwd)
picture=$(find "$root/assets" -type f \( -name '*.jpg' -o -name '*.png' \) -size +30k 2>/dev/null | sort | head -n 1)

people() {
  send "
    +messages all version=1 unread=3
    +conversation p-mia title=\"Mia Chen\" kind=person person=mia names=\"Mia Chen\" unread=0 version=1 time=$(ago 2)
      last=\"See you at seven\" last-by=\"Mia Chen\" writing=\"Mia Chen\" pinned
    +conversation g-lee title=\"Lee\" kind=group group=lee names=\"Bob Lee\nIda Lee\nBen\" unread=3 version=1 time=$(ago 9)
      last=\"Can we have pancakes?\" last-by=\"Ben\"
    +conversation g-choir title=\"Choir\" kind=group group=choir names=\"Mia Chen\nOmar Haddad\nKim Berg\nLeo Park\" unread=0 version=1
      time=$(ago 1500) last=\"The hall is free on Tuesday\" last-by=\"Kim Berg\" muted
    +conversation p-bob title=\"Bob Lee\" kind=person person=bob names=\"Bob Lee\" unread=0 version=1 time=$(ago 3100)
      last=\"The printer works again\" last-by=\"\" last-own
    +conversation p-sam title=\"Sam Ortiz\" kind=person person=sam names=\"Sam Ortiz\" unread=0 version=1 time=$(ago 40000)
      last=\"Thanks!\" last-by=\"Sam Ortiz\" closed
    +conversation p-kim title=\"Kim Berg\" kind=person person=kim names=\"Kim Berg\" unread=0 version=1 empty
    +conversation p-omar title=\"Omar Haddad\" kind=person person=omar names=\"Omar Haddad\" unread=0 version=1 empty
  "
}

case "$1" in
  empty) send '+messages all version=1 unread=0' ;;
  new)
    send '
      +messages all version=1 unread=0
      +conversation p-mia title="Mia Chen" kind=person person=mia names="Mia Chen" unread=0 version=1 empty
      +conversation g-lee title="Lee" kind=group group=lee names="Bob Lee\nIda Lee" unread=0 version=1 empty
    ' ;;
  *) people ;;
esac

mia() {
  local image=""
  [ -n "$picture" ] && image="{\"id\":\"d-6\",\"time\":$(ago 30),\"by\":\"mia\",\"name\":\"Mia Chen\",\"text\":\"This is where we were\",
    \"files\":[{\"name\":\"Harbor.png\",\"size\":240000,\"kind\":\"image/png\",\"path\":\"$picture\",\"state\":\"done\"}],
    \"reactions\":[{\"with\":\"😮\",\"names\":[],\"own\":true}]},"
  echo "[
    {\"id\":\"d-1\",\"time\":$(ago 1700),\"by\":\"mia\",\"name\":\"Mia Chen\",\"text\":\"Do you still have the recipe for the soup?\"},
    {\"id\":\"d-2\",\"time\":$(ago 1698),\"by\":\"mia\",\"name\":\"Mia Chen\",\"text\":\"The one with the lemons\"},
    {\"id\":\"d-3\",\"time\":$(ago 1650),\"own\":true,\"text\":\"Yes, it is this one: https://example.org/soup\nI take half of the salt.\",\"state\":\"read\",\"edited\":true,
      \"reactions\":[{\"with\":\"❤️\",\"names\":[\"Mia Chen\"]}]},
    {\"id\":\"d-4\",\"time\":$(ago 1640),\"by\":\"mia\",\"name\":\"Mia Chen\",\"text\":\"🎉\"},
    {\"id\":\"d-5\",\"time\":$(ago 1639),\"by\":\"mia\",\"name\":\"Mia Chen\",\"gone\":true},
    $image
    {\"id\":\"d-7\",\"time\":$(ago 25),\"by\":\"mia\",\"name\":\"Mia Chen\",\"files\":[{\"name\":\"Menu.pdf\",\"size\":1240000,\"kind\":\"application/pdf\",\"state\":\"asks\"}]},
    {\"id\":\"d-8\",\"time\":$(ago 6),\"own\":true,\"text\":\"Shall we go there tonight?\",\"state\":\"read\"},
    {\"id\":\"d-9\",\"time\":$(ago 2),\"by\":\"mia\",\"name\":\"Mia Chen\",\"text\":\"See you at seven\",
      \"reply\":{\"id\":\"d-8\",\"own\":true,\"text\":\"Shall we go there tonight?\"}}
  ]"
}

lee() {
  echo "[
    {\"id\":\"e-1\",\"time\":$(ago 190),\"own\":true,\"text\":\"Who is at home for dinner?\",\"state\":\"delivered\"},
    {\"id\":\"e-2\",\"time\":$(ago 180),\"by\":\"ida\",\"name\":\"Ida Lee\",\"text\":\"Me\"},
    {\"id\":\"e-3\",\"time\":$(ago 12),\"by\":\"bob\",\"name\":\"Bob Lee\",\"text\":\"I am, and I can cook\",
      \"reactions\":[{\"with\":\"👍\",\"names\":[\"Ida Lee\",\"Ben\"]},{\"with\":\"🙏\",\"names\":[],\"own\":true}]},
    {\"id\":\"e-4\",\"time\":$(ago 10),\"by\":\"ben\",\"name\":\"Ben\",\"text\":\"Yes!\"},
    {\"id\":\"e-5\",\"time\":$(ago 9),\"by\":\"ben\",\"name\":\"Ben\",\"text\":\"Can we have pancakes?\"}
  ]"
}

bob() {
  echo "[
    {\"id\":\"f-1\",\"time\":$(ago 3110),\"by\":\"bob\",\"name\":\"Bob Lee\",\"text\":\"Did you find out what was wrong?\"},
    {\"id\":\"f-2\",\"time\":$(ago 3105),\"own\":true,\"text\":\"A cable\",\"state\":\"failed\",\"reason\":\"It couldn’t be delivered within 30 days.\"},
    {\"id\":\"f-3\",\"time\":$(ago 3100),\"own\":true,\"text\":\"The printer works again\",\"state\":\"waiting\",\"for\":[\"Bob Lee\"]}
  ]"
}

# JSON has no single quotes here, but backslashes, which the protocol would take for its own.
quoted() {
  local text=${1//\\/\\\\}
  printf "'%s'" "${text//$'\n'/ }"
}

while IFS= read -r -d '\' message; do
  # A message can have several. Each is on its own: !kind seq target …, or ?kind seq target …
  while [[ $message =~ ([!?])([a-z-]+)\ ([0-9]+)\ ([a-z:_]+)([^!?$'\e']*) ]]; do
    message=${message#*"${BASH_REMATCH[0]}"}
    sign=${BASH_REMATCH[1]} kind=${BASH_REMATCH[2]} seq=${BASH_REMATCH[3]} rest=${BASH_REMATCH[5]}
    if [ "$sign" = '!' ]; then
      [ "$kind" = ack ] || send "!ack $kind $seq handled=true"
      continue
    fi
    [[ $rest =~ conversation=([pg]-[a-z]+) ]] && talk=${BASH_REMATCH[1]} || talk=
    case "$kind" in
      messages)
        more=
        case "$talk" in
          p-mia) found=$(mia) ;;
          g-lee) found=$(lee) more='unread=3 first-unread=e-3' ;;
          p-bob) found=$(bob) ;;
          *) found='[]' ;;
        esac
        [ "$1" = new ] && found='[]' more=
        send ".messages $seq messages=$(quoted "$found") $more" ;;
      files) send ".files $seq messages=$(quoted "$([ "$talk" = p-mia ] && mia || echo '[]')")" ;;
      find)
        send ".find $seq messages='[{\"id\":\"d-1\",\"conversation\":\"p-mia\",\"title\":\"Mia Chen\",\"name\":\"Mia Chen\",\"time\":$(ago 1700),
          \"text\":\"Do you still have the recipe for the soup?\"}]'" ;;
      write) send ".write $seq error=\"This is only a demonstration.\"" ;;
      pin | mute)
        flag=pinned
        [ "$kind" = mute ] && flag=muted
        [[ $rest == *on=false* ]] && flag="~$flag"
        send ".$kind $seq @conversation $talk $flag" ;;
      edit | delete | react | retry | save | mark-read) send ".$kind $seq" ;;
      *) send ".$kind $seq error=unhandled" ;;
    esac
  done
done
