# Release notes come from commits, through git-cliff

git-cliff writes the notes of each GitHub release from the commits since the last tag, for bealslib and for projects on
the `release` template. Commit subjects are already enforced and branches are merged locally, mostly without pull
requests, so the commits are the only complete list of changes. `beals semver` does the version and the tag, and the
workflow publishes, so the notes were the only part missing.

The generated list is also the changelog: there is no `CHANGELOG.md`, as git-cliff can write the whole history from the
tags at any time. A release needs nothing by hand. One that breaks something should get a few sentences on how to
migrate, added at the top of the GitHub release after it is published.

## Considered options

- **GitHub's generated notes** (`--generate-notes`, used here up to v0.4.3): built from pull requests, so a release here
  was little more than a link to the diff.
- **semantic-release, release-it**: they also do the version, the tag and the release, which `beals semver` and the
  workflow do already, and they need Node. semantic-release takes the version from the commits; here the owner picks it.
- **GoReleaser**: builds and publishes packages. It would replace build jobs that work, and its MSI installers are paid.
  Worth another look if we want winget or Homebrew packages.
- **Notes written by an LLM (as mise does), or a draft to edit before each release (as SolidCraft does)**: worth it for many
  users. Here they would add a cost or a wait to every release.

## Consequences

- A commit subject is text that users read. `chore`, `build`, `ci`, `test` and `style` commits are left out, and a
  breaking change is only listed as one if its commit is marked (`feat(x)!:` or a `BREAKING CHANGE:` footer).
- bealslib's `cliff.toml` is the template's: `release_template.rs` compares them, so change both.
