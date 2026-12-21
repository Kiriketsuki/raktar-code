# kTemplate sound archive

From the repository root, run:

```sh
python -m http.server 8033 --bind 127.0.0.1 --directory showcase/audio
```

Open [Ledger FM](http://localhost:8033/index.html) or [Fleet Chorus](http://localhost:8033/fleet.html). Press Play. Both instruments also run by opening their HTML files directly. Playback uses local assets and Web Audio.

## Use a cue in a release

Run this command in a checkout with both tags and their history:

```sh
node scripts/sonify.mjs v0.1.0 v0.1.1 --out release-cue.wav
```

Attach the WAV to the release notes or embed it in the docs site. Each commit contributes pitch and stereo position from its hash. Its commit type picks the instrument. The cue samples up to twelve commits and ends on the release motif. [Hear the v0.1.1 cue](media/v0.1.1.wav).

For UI feedback, copy the three [CC0 event sounds](../../assets/sound/README.md) into the site and play them when the listener enables sound. The template can adopt the standalone [sonify command](../../scripts/sonify.mjs) and sound pack independently of either instrument.

## Volume I · Ledger FM

One measure plays each of the 26 first-parent commits from `0c0249f` through `5d30c84`. The commit hash selects notes and shaker hits. The two version tags close the piece with a bell cadence. Use the slider to audition a commit or mute individual modules. **Simulate drift** detunes the choir and adds shaker hits.

[Listen to the 75-second recording](media/ledger-fm.mp3) or [view the instrument](media/instrument.png). Measures 20 through 22 show drift. To render the recording as a WAV, run `node showcase/audio/render.mjs ledger.wav`.

## Volume II · Fleet Chorus

[Listen to the 2:37 stereo master](media/fleet-chorus.mp3). Headphones make it easier to place each reply. The template calls from the centre. Fifteen receivers answer at fixed positions from left to right. Each receiver has a different harmonic spectrum and attack. The terrain samples the master analyser. The trace below it shows the mixed waveform.

| Time | Passage | What to listen for |
| --- | --- | --- |
| 0:00 | Carrier tone | The first calls leave space for three station replies. |
| 0:26 | Roll call | The pulse and wire ticks enter. |
| 0:51 | Interference | Close pitches beat against each other in the replies. |
| 1:26 | Return to pitch | A sync call bends the receiver back into unison. |
| 1:55 | Tag procession | Octave replies and a bright arpeggio join the rhythm. |
| 2:24 | Last light | The pulse recedes. A tag cadence rings into the room. |

During playback, select **Drifting**, choose a receiver and press **Sync**. That receiver returns to pitch while its neighbours keep beating. Change the intensity to bring percussion in or out. **Merge PR** plays a three-note stinger. **Push tag** plays five bells. Choose a module preset to hear the layers it enables. Select **Follow the score** in both state and intensity to restore the arrangement.

The score simulates the fleet state and operations. The station bank uses the [retrofit map](../../docs/retrofit/README.md) at `5d30c84`. It retains six wave sizes and assigns synthetic receivers R01 to R15. Commit hashes from Volume I select reply pitches. The six module tracks and three presets come from the module registry and manifest. Run `node showcase/audio/snapshot.mjs` with the v0.1.1 catalog to rebuild this snapshot.

[Passing](media/fleet-passing.png) · [Drifting](media/fleet-drifting.png) · [Releasing](media/fleet-releasing.png)

To reproduce the MP3, install Python Playwright, its Chromium browser and FFmpeg. Run `python showcase/audio/render-fleet.py fleet-chorus.mp3`. The renderer schedules the full score in an offline Web Audio context. It accepts `--chromium PATH` for an existing Chromium installation.

All synthesis, artwork and music are original. The repository license covers the instruments and recordings. The event WAV files in `assets/sound/` carry the CC0 dedication.
