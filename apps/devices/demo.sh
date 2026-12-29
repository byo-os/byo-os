#!/bin/bash
# Devices and people that nobody has, to look at the window without `byo-devices`
#
#   cargo run -p byo-orchestrator, with this as a process called “devices” instead of byo-devices, next to byo-device-center
#
#   demo.sh            with an account, in a family as an organizer
#   demo.sh child      the account of a child in that family
#   demo.sh recovered  after getting back in, on the new device
#   demo.sh rejoin     the same on one of the others
#   demo.sh waiting    signed in with a password, but one has to wait
#   demo.sh lost       one device is lost, someone has changed how to get back in, and someone was refused
#   demo.sh guests     with a guest pass, and open for anyone nearby
#   demo.sh move       a device that has an account already gets into another one
#   demo.sh new        without one, for connecting two devices
#   demo.sh removed    removed from the account
#
# See services/devices/CONNECTED.md.

send() {
  printf '\e_B %s \e\\' "$1"
}

send "+link link"
now=$(date +%s)
words="abandon ability able about above absent absorb abstract absurd abuse access accident \
account accuse achieve acid acoustic acquire across act action actor actress actual"
grants='[{"feature":"print","answer":"never","from":"person:bob"},{"feature":"media","answer":"ask"}]'

ready() {
  send "
    +link-account account state=ready name=\"Ana Silva\" server=\"devices.example.org\" server-state=online recovery=\"devices people\"
      passwords passphrase passphrase-when=once
    +linked-group friends name=\"Friends\" kind=list
    +linked-group choir name=\"Choir\" kind=list
    +linked-group lee name=\"Lee\" kind=family shared role=organizer state=member
    +group-member lee-ana group=lee person=me own name=\"Ana Silva\" role=organizer state=member
    +group-member lee-bob group=lee person=bob name=\"Bob Lee\" role=adult state=member
    +group-member lee-ben group=lee person=ben name=\"Ben\" role=child state=member by=bob
    +group-member lee-ida group=lee person=ida name=\"Ida Lee\" role=adult state=invited by=bob
    +group-question q1 group=lee child=ben what=people about=\"Mia Chen\"
    +child-limit l1 child=ben what=groups answer=always
    +child-decision d1 child=ben what=people about=\"Omar Haddad\" allow by=bob time=$((now - 200000))
    +child-decision d2 child=ben what=send about=\"Omar Haddad\" time=$((now - 90000))
    +linked-group flat name=\"Harbor Street 4\" kind=household shared role=adult state=invited by=mia
    +group-member flat-mia group=flat person=mia name=\"Mia Chen\" role=organizer state=member
    +group-member flat-leo group=flat person=leo name=\"Leo Park\" role=adult state=member by=mia
    +linked-device here name=\"Ana’s Laptop\" kind=laptop system=\"BYO/OS on Fedora 43\" own this state=online computer=pc1
    +linked-device bobhere name=\"Bob on Ana’s Laptop\" kind=laptop person=bob state=offline seen=$((now - 90000)) computer=pc1
    +linked-device phone name=\"Ana’s Phone\" kind=phone system=\"BYO/OS on postmarketOS\" own state=online way=local rtt=4
      services=\"send shell screen input ring sound\"
    +linked-device attic name=\"Attic\" kind=server system=\"Debian 13\" own state=online way=relayed rtt=48
      services=\"send shell store\" manage=\"status logs updates install lock restart\"
    +linked-device tv name=\"Living Room\" kind=tv own shared state=asleep services=\"send mirror sound\"
    +linked-device old name=\"Old Desktop\" kind=desktop own state=offline seen=$((now - 260000)) services=\"send shell screen\"
    +linked-device tablet name=\"Bob’s Tablet\" kind=tablet person=bob state=online way=direct rtt=21 services=\"send screen\"
    +linked-person ben name=\"Ben\" state=accepted
    +linked-person kim name=\"Kim Berg\" groups=\"friends\" state=accepted recovered
    +linked-person bob name=\"Bob Lee\" state=accepted verified address=\"bob@example.org\"
    +linked-person mia name=\"Mia Chen\" groups=\"friends choir\" state=accepted trusted
    +linked-person omar name=\"Omar Haddad\" state=asks address=\"omar@example.org\"
    +linked-group office name=\"Harbor Office\" kind=team shared role=administrator state=member devices=\"here\"
    +group-member office-sam group=office person=sam name=\"Sam Ortiz\" role=organizer state=member
    +group-member office-kim group=office person=kim name=\"Kim Berg\" role=member state=member
    +linked-person sam name=\"Sam Ortiz\" state=accepted verified
    +linked-device desk1 name=\"Front Desk\" kind=desktop person=sam state=online way=direct manage=\"status logs updates install lock restart\"
    +linked-device desk2 name=\"Meeting Room\" kind=desktop person=kim state=online way=direct manage=\"status logs updates restart\"
    +link-manager m1 to=\"person:sam\" name=\"Sam Ortiz\"
    +help-session h1 name=\"Bob Lee\" state=active control
    +nearby-device near name=\"Mia’s Phone\" kind=phone
    +link-use u1 device=tablet feature=send time=$((now - 700))
    +link-use u2 device=phone feature=clipboard time=$((now - 9000))
  "
}

child() {
  send "
    +link-account account state=ready name=\"Ben\" recovery=\"people\"
    +linked-device here name=\"Ben’s Tablet\" kind=tablet system=\"BYO/OS on Fedora 43\" own this state=online
    +linked-group lee name=\"Lee\" kind=family shared role=child state=member
    +group-member lee-ana group=lee person=ana name=\"Ana Silva\" role=organizer state=member
    +group-member lee-bob group=lee person=bob name=\"Bob Lee\" role=adult state=member
    +group-member lee-ben group=lee person=me own name=\"Ben\" role=child state=member
    +linked-person ana name=\"Ana Silva\" state=accepted verified trusted
    +linked-person bob name=\"Bob Lee\" state=accepted
    +linked-person omar name=\"Omar Haddad\" groups=\"friends\" state=accepted
    +child-limit l1 what=groups answer=always
    +child-decision d1 what=people about=\"Omar Haddad\" allow by=bob time=$((now - 200000))
    +child-decision d2 what=send about=\"Omar Haddad\" by=ana time=$((now - 90000))
  "
}

case "$1" in
  child) child ;;
  recovered)
    ready
    send "@linked-device phone not-rejoined @linked-device attic not-rejoined @linked-device old not-rejoined" ;;
  rejoin)
    ready
    send "+linked-device new name=\"Ana’s New Laptop\" kind=laptop own state=online unconfirmed joined=password" ;;
  lost)
    ready
    send "
      @linked-device phone lost=waiting state=offline erasable
      +link-change c1 what=password device=phone until=$((now + 80000))
      +link-refusal r1 device=tablet feature=screen time=$((now - 1800))
      +link-refusal r2 device=desk1 feature=shell time=$((now - 9000))
    " ;;
  guests)
    ready
    send "
      @link-account account receiving=$((now + 600))
      +link-invite g1 purpose=guest features=\"play print\" way=text state=waiting until=$((now + 20000))
        text=\"byo-guest1:GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ\"
    " ;;
  move)
    ready
    send "+link-invite i0 purpose=device state=asks name=\"Studio Computer\" move account=\"Kim\"" ;;
  waiting) send "+link-account account state=none wait=$((now + 80000))" ;;
  new) send '+link-account account state=none' ;;
  removed) send '+link-account account state=removed' ;;
  *) ready ;;
esac

number=0
named=
while IFS= read -r -d '\' message; do
  # A message can have several. Each is on its own: !kind seq target …, or ?kind seq target …
  while [[ $message =~ ([!?])([a-z-]+)\ ([0-9]+)\ ([a-z:_]+)([^!?$'\e']*) ]]; do
    message=${message#*"${BASH_REMATCH[0]}"}
    sign=${BASH_REMATCH[1]} kind=${BASH_REMATCH[2]} seq=${BASH_REMATCH[3]} rest=${BASH_REMATCH[5]}
    if [ "$sign" = '!' ]; then
      [ "$kind" = ack ] || send "!ack $kind $seq handled=true"
      continue
    fi
    case "$kind" in
      create-account)
        send ".create-account $seq"
        send "
          +link-account account state=ready name=\"Ana Silva\" recovery=none
          +linked-device here name=\"Ana’s Laptop\" kind=laptop system=\"BYO/OS on Fedora 43\" own this state=online
        "
        [ "$number" = 0 ] || send "@link-invite i$number state=asks ~found"
        named=yes ;;
      recovery-kit) send ".recovery-kit $seq text=\"byo1:NVXW4ZLTMVRXEZLUOJQW443GN5ZG22LOM4QG6YTK\" words=\"$words\"" ;;
      recover)
        # With a password, a code comes by email.
        [[ $rest == *way=password* ]] && send ".recover $seq" || send ".recover $seq digits=482915" ;;
      get-help)
        [[ $rest == *way=code* ]] && send ".get-help $seq code=\"7421-guitar-orbit\" until=$(($(date +%s) + 300))" ||
          send ".get-help $seq +help-session h2 name=\"Mia Chen\" state=waiting" ;;
      end-help) send ".end-help $seq -help-session ${rest##*session=}" ;;
      setup-code) send ".setup-code $seq code=\"3380-harbor-violin\" until=$(($(date +%s) + 3600))" ;;
      manage)
        case "$rest" in
          *task=status*) send ".manage $seq text=\"Up 12 days\n3 updates available\n412 GB free\"" ;;
          *task=logs*) send ".manage $seq text=\"09:12 backup finished\n09:40 disk check finished\"" ;;
          *task=lock*) send ".manage $seq error=offline" ;;
          *) send ".manage $seq" ;;
        esac ;;
      management-log)
        send ".management-log $seq log='[{\"who\":\"Sam Ortiz\",\"time\":$((now - 5000)),\"did\":[\"Installed updates\",\"Restarted\"]},{\"who\":\"Sam Ortiz\",\"time\":$((now - 400000)),\"did\":[]}]'" ;;
      allow-management | give-help) send ".$kind $seq" ;;
      forbid-management) send ".forbid-management $seq -link-manager m1" ;;
      sign-in) send ".sign-in $seq digits=482915" ;;
      sign-in-code)
        send ".sign-in-code $seq wait=$((now + 80000)) @link-account account wait=$((now + 80000))" ;;
      confirm-device) send ".confirm-device $seq @linked-device new ~unconfirmed" ;;
      set-password)
        send ".set-password $seq @link-account account email=\"ana@example.org\" recovery=\"devices people password\"" ;;
      set-passphrase) send ".set-passphrase $seq @link-account account passphrase" ;;
      remote-access)
        case "$rest" in
          *backups=true*) change=passphrase-backups ;;
          *backups=false*) change='~passphrase-backups' ;;
          *) change="passphrase-when=${rest##*ask=}" ;;
        esac
        send ".remote-access $seq @link-account account $change" ;;
      create-group)
        send ".create-group $seq group=new-group
          +linked-group new-group name=\"New Group\" kind=household shared role=organizer state=member" ;;
      join-group) send ".join-group $seq @linked-group flat state=member" ;;
      leave-group) send ".leave-group $seq -linked-group flat" ;;
      answer-child) send ".answer-child $seq -group-question q1" ;;
      grants) send ".grants $seq grants='$grants'" ;;
      invite | join)
        number=$((number + 1))
        if [ "$kind" = join ] && [[ $rest == *purpose=guest* ]]; then
          send "
            +link-invite i$number purpose=guest way=text state=done name=\"Living Room\"
            +linked-device host name=\"Living Room\" kind=tv state=online guest may=\"play print\" until=$((now + 20000))
            .join $seq invite=i$number
          "
          continue
        fi
        if [[ $rest == *purpose=guest* ]]; then
          send "
            +link-invite i$number purpose=guest features=\"play print\" way=text state=waiting until=$((now + 20000))
              text=\"byo-guest1:GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ\"
            .invite $seq invite=i$number
          "
          continue
        fi
        purpose=device
        [[ $rest == *purpose=person* ]] && purpose=person
        [[ $rest == *purpose=child* ]] && purpose=child
        send "
          +link-invite i$number purpose=$purpose way=text state=waiting until=$((now + 100000))
            code=\"7421-guitar-orbit\" text=\"byo1:NVXW4ZLTMVRXEZLUOJQW443GN5ZG22LOM4QG6YTKMVRXI43\"
          .$kind $seq invite=i$number
        "
        # As if somebody had entered the code after a while. The first one stays, to look at it.
        if [ "$1" = new ] && [ "$kind" = join ] && [ -z "$named" ]; then
          # Neither has an account yet, so someone enters a name.
          send "@link-invite i$number state=name found name=\"Mia’s Phone\""
        elif [ "$kind" = join ] || [[ $rest == *way=compare* ]]; then
          send "@link-invite i$number state=compare digits=482915 name=\"Mia’s Phone\""
        fi ;;
      confirm)
        send ".confirm $seq @link-invite i$number state=done" ;;
      cancel)
        send ".cancel $seq -link-invite i$number" ;;
      pause)
        [[ $rest == *on=true* ]] && change=paused || change='~paused'
        send ".pause $seq @link-account account $change" ;;
      rename-account | forget-refusal | group-devices) send ".$kind $seq" ;;
      lost)
        case "$rest" in
          *do=lock*) send ".lost $seq @linked-device phone lost=waiting" ;;
          *do=found*) send ".lost $seq @linked-device phone ~lost" ;;
          *) send ".lost $seq" ;;
        esac ;;
      replace-device) send ".replace-device $seq -linked-device ${rest##*old=}" ;;
      refuse-change) send ".refuse-change $seq -link-change c1" ;;
      delete-account) send ".delete-account $seq @link-account account state=none" ;;
      allow-erase)
        [[ $rest == *on=true* ]] && change=erasable || change='~erasable'
        send ".allow-erase $seq @linked-device here $change" ;;
      receive-nearby)
        [[ $rest == *seconds=0* ]] && until=0 || until=$(($(date +%s) + 600))
        send ".receive-nearby $seq @link-account account receiving=$until" ;;
      visible)
        [[ $rest == *seconds=0* ]] && until=0 || until=$(($(date +%s) + 600))
        send ".visible $seq @link-account account visible=$until" ;;
      *) send ".$kind $seq error=unhandled" ;;
    esac
  done
done
