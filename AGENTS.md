# Ortu agent instructions

Before preparing or publishing a release, follow the [release checklist](docs/BUILD_AND_RELEASE.md#publishing-a-version). Confirm the version and channel with the maintainer. Never publish or replace release assets without explicit approval.

Use the `native build` workflow, not a manually created GitHub release. A new `vX.Y.Z` release is stable and can become the default installer download. Use a suffix such as `-rc.1` for a preview. Verify the GitHub prerelease flag and all three binaries after publication.
