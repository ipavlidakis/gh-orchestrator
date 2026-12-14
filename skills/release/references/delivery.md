# DMG delivery

## Prepare a candidate

1. Use a clean checkout at the exact release revision. Check the version and build against the current published releases. Use a numeric version tag for a stable release so the Homebrew cask resolves the asset URL.
2. Check for a Developer ID Application identity, its team ID, a notarytool Keychain profile, and the shipping GitHub OAuth client ID. Use local config or `APPLE_DEVELOPER_ID_APPLICATION`, `APPLE_DEVELOPER_TEAM_ID`, `APPLE_NOTARY_PROFILE`, and `GH_ORCHESTRATOR_GITHUB_CLIENT_ID` in the environment. Keep repository examples free of credentials.
3. Use a fresh artifact output directory. `script/release_dmg.sh` removes the specified directory before packaging. The script loads `Config/Release.local.json` by default, which can enable upload or publication. Pass an explicit private config for local-only packaging. Set `upload`, `createRelease`, `skipNotarization`, and `allowDirty` to `false` in it. Omit the GitHub token. Signing, notarization, and OAuth values can come from the environment.

```bash
./script/release_dmg.sh --config "$release_config" \
  --version "$release_version" --build "$release_build" \
  --output-dir "$release_output"
```

For `release_output`, choose a fresh task-owned path. Use the host's build output rules for the archive. The current script invokes `xcodebuild archive` internally and exposes no DerivedData or result-bundle flags. If the host requires those flags, arrange for the host's archive runner to supply them and filter Xcode output with `xcsift`.

## Verify the artifact

- Confirm the archive's app version, build, and minimum macOS version. Check that the release executable includes both `arm64` and `x86_64` with `lipo -archs`.
- Check the app and DMG signatures with `codesign --verify`. Check the notarization result and run `xcrun stapler validate` against the DMG. Assess the signed app with Gatekeeper when verifying installation.
- Compare the DMG's `shasum -a 256` with the generated `.sha256.txt` file. Keep both files together and record the source SHA.

## Authorized publication

Use the [release script](../../../script/release_dmg.sh) or the host's release integration, according to the requested stage. Check whether the named tag or its assets already exist. Verify the source revision of an existing tag before uploading. The script can create a draft and upload both assets before publishing. To use it for an authorized draft, provide `GITHUB_TOKEN` through the credential mechanism, set the exact SHA in the config's `targetCommitish`, pass the intended `--tag`, and use `--upload --create-release --draft`. Use `--prerelease` for a prerelease. Verify the tag SHA and both assets before publishing a stable draft. When updating draft metadata through an API, retain the intended tag explicitly.

Publishing the latest stable release triggers [`homebrew.yml`](../../../.github/workflows/homebrew.yml). It checks the public DMG against its uploaded checksum and commits the cask update to the default branch. Confirm the workflow result and the cask's `version` and `sha256`. Use `python3 script/test_homebrew_release.py` when changing the cask automation. Inspect a failed publication or upload before retrying so a rerun uses the original revision, tag, and assets.
