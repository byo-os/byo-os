#!/bin/bash
# Text and an interface that go from top to bottom, in a few lines of bash. See `VERTICAL.md`.

send() {
  printf '\e_B %s \e\\' "$1"
}

# 夏目漱石, 吾輩は猫である (1905), and a sentence with numbers and Latin letters
cat='吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。吾輩はここで始めて人間というものを見た。'
more='「12月3日（土）」に、London から手紙が25通も届いた……！'
# Article 1 of the Universal Declaration of Human Rights. The usual file has letters that are wrong, which were
# corrected here after the version in Cyrillic.
rights='ᠬᠦᠮᠦᠨ ᠪᠦᠷ ᠲᠥᠷᠥᠵᠦ ᠮᠡᠨᠳᠡᠯᠡᠬᠦ ᠡᠷᠬᠡ ᠴᠢᠯᠥᠭᠡ ᠲᠡᠢ᠂ ᠠᠳᠠᠯᠢᠬᠠᠨ ᠨᠡᠷ᠎ᠡ ᠲᠥᠷᠥ ᠲᠡᠢ᠂ ᠢᠵᠢᠯ ᠡᠷᠬᠡ ᠲᠡᠢ ᠪᠠᠶᠢᠳᠠᠭ᠃'

send "
  +view page class=\"absolute left-0 top-0 w-full h-full flex-row gap-6 p-6 bg-surface\" {
    +view japanese class=\"h-full flex-row-reverse gap-6 p-6 rounded-xl border border-line\" {
      +text first content=\"$cat\" lang=ja class=\"writing-vertical-rl h-full text-xl text-fg\"
      +text second content=\"$more\" lang=ja class=\"writing-vertical-rl combine-digits h-full text-xl text-fg\"
    }
    +view mongolian class=\"h-full flex-row gap-6 p-6 rounded-xl border border-line\" {
      +text article content=\"$rights\" lang=mn class=\"writing-vertical-lr h-full text-2xl text-fg\"
      +text mixed content=\"ᠮᠣᠩᠭᠣᠯ Unicode 17 中文 ᠪᠢᠴᠢᠭ᠌\" lang=mn class=\"writing-vertical-lr h-full text-2xl text-fg underline\"
    }
    +view turned class=\"flow-vertical h-full flex-row rounded-xl border border-line overflow-hidden\" {
      +view sidebar class=\"w-52 h-full flex-col gap-2 p-3 border-e border-line\" {
        +button one label=\"ᠮᠣᠩᠭᠣᠯ\" variant=primary
        +button two label=\"ᠪᠢᠴᠢᠭ᠌\"
        +button three label=\"ᠬᠦᠮᠦᠨ\"
      }
      +view content class=\"flex-1 h-full flex-col gap-4 p-4\" {
        +text title content=\"ᠮᠣᠩᠭᠣᠯ ᠪᠢᠴᠢᠭ᠌\" lang=mn class=\"text-3xl text-fg\"
        +text body content=\"$rights\" lang=mn class=\"w-full text-lg text-fg\"
        +view row class=\"w-full flex-row items-center gap-3\" {
          +switch on checked
          +checkbox check label=\"ᠬᠦᠮᠦᠨ\" checked
        }
        +segmented parts options=\"a=ᠨᠢᠭᠡ\nb=ᠬᠣᠶᠠᠷ\" value=a
        +progress-bar progress value=40 max=100
        +text-field field value=\"ᠮᠣᠩᠭᠣᠯ text\"
        +view space class=\"flex-1\"
        +view buttons class=\"w-full flex-row gap-2\" {
          +view between class=\"flex-1\"
          +button no label=\"ᠦᠭᠡᠢ\"
          +button yes label=\"ᠲᠡᠶᠢᠮᠦ\" variant=primary
        }
      }
    }
  }"

while IFS= read -r -d '\' message; do
  if [[ $message =~ \!([a-z]+)\ ([0-9]+) && ${BASH_REMATCH[1]} != ack ]]; then
    send "!ack ${BASH_REMATCH[1]} ${BASH_REMATCH[2]} handled=true"
  fi
done
