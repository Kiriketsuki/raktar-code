# kTemplate sound pack

These three original stereo cues use 44.1 kHz, 16-bit PCM. Each has a different rhythm and pitch contour. A client can play them alongside its existing status text when a listener enables audio.

| File | Event | Sound |
| --- | --- | --- |
| [check-pass.wav](check-pass.wav) | Check passed | Two rising notes |
| [check-fail.wav](check-fail.wav) | Check failed | Three falling notes |
| [release.wav](release.wav) | Tag pushed | Five ascending bells |

## Adoption

Copy the WAV files into a docs site's media directory. In a release job with the tag history available, run `node scripts/sonify.mjs PREVIOUS_TAG NEW_TAG --out release-cue.wav`. Attach the output to the release or link it from the notes. The script also works when copied into a child repo. It needs only Git and Node 20 or later.

The cue covers commits reachable from the end tag after the start tag. Each selected hash sets pitch and stereo position. Conventional commit types set the instrument. Long ranges use twelve evenly spaced commits in topological order. The last phrase sounds the release signal.

## License

The authors dedicate **check-pass.wav**, **check-fail.wav** and **release.wav** to the public domain under [CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/). The recordings contain only synthesized tones. To reproduce them, run `node scripts/sonify.mjs --pack NEW_DIRECTORY`.
