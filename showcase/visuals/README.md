# kTemplate field guide

Run the guide from the repository root. Open the local address it prints.

```sh
node showcase/visuals/serve.mjs
```

## Pages

- **Fleet atlas** maps 15 anonymous stations to evenly spaced samples from 26 public first-parent commits through v0.1.1. Files changed set the base elevation. Drag to orbit. Select a station and switch layers to change its elevation. Each station starts with an example preset. The fleet names and configurations stay private.
- **Module explorer** lists CLI toggles, valid values, effective preset defaults, settings and catalog files. Search by toggle or file. Link to an entry with a fragment such as `modules.html#harness.fitness`.
- **Release traces** replays issue #27 through PR #28 to v0.1.0, and issue #29 through PR #30 to v0.1.1. Choose a tag, pause playback or click a stage to inspect its public record.

The guide uses local JavaScript, CSS, JSON and original WebGL shaders. Motion starts paused if the browser requests reduced motion. Station selection and both reference pages work without WebGL.

## Add the guide to GitHub Pages

The static site lives in [docs/site](../../docs/site). After a catalog or preset change, rebuild the JSON from a full checkout with both release tags:

```sh
node showcase/visuals/build.mjs
```

Publish the contents of `docs/site/` as a Pages artifact. A workflow can run the build after checkout with full history and tags, then pass `docs/site` to its Pages upload step. A repository that already publishes `/docs` can keep that source and link to `site/`. Asset links are relative to the page, so both deployment paths work.

The builder reads the toggle tree and presets in `scripts/lib/manifest.mjs`, the ownership and block registries in `scripts/lib/modules.mjs`, and local Git objects. The two release case studies pin verified public PR head names. Add a case to the builder to extend the historical window. Rebuilding reads the current module catalog on every run.

## Media

[Recorded tour](media/field-guide.mp4) · [Fleet atlas](media/fleet-atlas.png) · [Module explorer](media/module-explorer.png) · [Release trace](media/release-trace.png)
