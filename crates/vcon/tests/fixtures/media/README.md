# Recordings of real encoders

A tone of 440 Hz, some hundredths of a second long, in each format whose
channels `vcon::media` counts, and in two it does not read (`layer2.mp2` and
`flac-in-ogg.oga`). The tests of `src/media.rs` read them.

ffmpeg n9.0.2 made them on 2026-12-28, with its encoders `pcm_s16le`, `flac`,
`libopus`, `libvorbis`, `libmp3lame` and `mp2`:

```sh
ffmpeg -f lavfi -i "sine=frequency=440:sample_rate=RATE:duration=SECONDS" \
  -af "aformat=channel_layouts=LAYOUT" -map_metadata -1 \
  -fflags +bitexact -flags:a +bitexact -c:a ENCODER FILE
```

`stereo-tagged.mp3` has an ID3v2.4 tag with a title of some 200 characters, so
that the size of the tag takes two bytes. `six-channels.wav` has the extensible
`fmt ` chunk that WAV files of more than two channels have.
