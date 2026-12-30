# GHOrchestrator product website

Static HTML and CSS. A small script detects the system and copies commands; the page works without it. No build step or frontend dependencies.

Live URL: https://ipavlidakis.github.io/gh-orchestrator/

## Preview

From the repository root:

```sh
python3 -m http.server 8080 --directory docs
```

Open http://localhost:8080. The page uses relative asset paths so it also works under the GitHub Pages repository prefix.

## Publish and update

In the repository's **Settings → Pages**, choose **Deploy from a branch**, select **main** and **/docs**, then save. GitHub Pages publishes this directory directly; `.nojekyll` keeps it a plain static site.

Subsequent pushes to `main` publish automatically through GitHub's built-in Pages deployment. No custom workflow or build step is needed.

Edit `index.html` (including its embedded CSS) or `install.js`, preview at desktop and mobile widths, then commit and push to `main`. The install commands match the casks and the Scoop manifest, and [install.md](install.md) holds the details. Download links point to the latest release, so a release needs no version edit.

## Media

The gallery shows fictional pull requests and repositories, each with a light and
a dark image. The `mac-*` images come from [the captures](../Design/GPUIRedesign/README.md).
The `windows-*` and `linux-*` images come from the captures of the Portable
workflow; the Linux ones are cropped to the window. When you replace an image,
keep the `width` and `height` in `index.html` equal to its pixels. The older
intro video and Insights capture remain in the asset directory.

Screenshots load lazily. No analytics, cookies or third-party embeds are used.
