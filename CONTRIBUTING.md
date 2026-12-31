# Contributing to StudyPal

**English** · [简体中文](CONTRIBUTING.zh-CN.md)

Thanks for helping make StudyPal better! Bug reports, documentation fixes, translations, test fixtures and code are all welcome.

By participating you agree to follow our [Code of Conduct](CODE_OF_CONDUCT.md).

## Ways to contribute

- **Report a bug** — use the [bug report form](https://github.com/zjmdong/studypal/issues/new/choose). Include your system and its version, StudyPal version, camera/microphone model and exact steps.
- **Suggest a feature** — open a feature request and describe the study situation it helps with.
- **Improve the docs** — typo fixes and clearer explanations are always appreciated. Please keep the English and Chinese versions in sync, or say in the PR which one still needs updating.
- **Write code** — pick an issue labelled `good first issue` or `help wanted`, or open an issue first for larger changes so we can agree on the approach.

> [!IMPORTANT]
> Never attach API keys, `.env.local`, recordings of real students or other personal data to issues or pull requests. Report security problems privately — see [SECURITY.md](SECURITY.md).

## Development setup

Follow the [development guide](docs/development.md) to install the tools and build the app for your system.

## Branches

- `main` — stable, released versions only.
- `dev` — day-to-day development. **Open pull requests against `dev`.**

## Pull request checklist

1. Fork the repository and create a branch from `dev`, e.g. `fix/wake-word-timeout`.
2. Keep each PR focused on one change. Separate refactors from behaviour changes.
3. Make sure it builds and the relevant checks pass:
   ```sh
   cargo fmt --all --check
   cargo test --locked -p studypal-harness
   bash macos-app/build.sh test        # on a Mac
   .\windows-app\build.ps1 test        # on Windows
   ```
4. For UI changes, add screenshots (light and dark if relevant) and provide both Chinese and English strings. A change to one app that people can see usually belongs in the other as well; say in the PR if it is still missing there.
5. Keep behaviour in the shared Rust backend where you can, so both apps stay the same.
6. Update the docs when behaviour or setup changes.
7. Fill in the pull request template.

## Commit messages

We follow [Conventional Commits](https://www.conventionalcommits.org/):

```text
feat(voice): guide hands-free wake word enrollment
fix(ui): show a slashed hand when gesture wake is off
docs: explain camera rotation
```

Common types: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build`, `chore`. Write the subject in the imperative mood and keep it under about 72 characters.

## Third-party code and models

If you add a dependency, model or asset, make sure its license is compatible with Apache-2.0 and add its notice to `licenses/`. Pin downloads to an exact version and SHA-256, as `setup.sh` and `setup.ps1` do.

## License

By contributing, you agree that your contributions are licensed under the [Apache License 2.0](LICENSE).
