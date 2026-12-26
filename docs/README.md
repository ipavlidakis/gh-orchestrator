# GHOrchestrator product website

Static HTML, CSS and a small clipboard enhancement. No build step or frontend dependencies.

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

Edit `index.html` (including its embedded CSS) or `install.js`, preview at desktop and mobile widths, then commit and push to `main`. The Homebrew commands match the tap in this repository. Download links always point to the latest stable GitHub release, so releases require no website version edit.

## Media

The gallery uses historical SwiftUI screenshots with fictional data. The older
intro video and Insights capture remain in the asset directory. When updating
the gallery, capture the shipping app and keep each image's HTML width and height
consistent with its exported dimensions. Update the media URL version query in
`index.html` when replacing assets so returning visitors load the new captures.

Screenshots load lazily. No analytics, cookies or third-party embeds are used.
