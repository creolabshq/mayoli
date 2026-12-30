#!/bin/sh
set -eu

mkdir -p target/voices
synthesize() {
    wave="target/voices/$1-$2.wav"
    say -v "$1" --file-format=WAVE --data-format=LEI16@16000 -o "$wave" "$3"
    ffmpeg -y -v error -i "$wave" -af 'adelay=300:all=1,apad=pad_dur=0.5' -ac 1 -ar 16000 -f s16le "target/voices/$1-$2.pcm"
}

for voice in Jacques Thomas; do
    synthesize "$voice" oui "Oui"
    synthesize "$voice" non "Non"
    synthesize "$voice" chaton "Un chaton"
    synthesize "$voice" negation "Pas un chaton"
done
