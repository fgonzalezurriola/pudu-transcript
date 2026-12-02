# Repository instructions

## Agent skills

### Issue tracker

Issues and specs are tracked as local Markdown files under `.scratch/`. See `docs/agents/issue-tracker.md`.

### Triage labels

Use the default five-role Matt Pocock triage vocabulary. See `docs/agents/triage-labels.md`.

### Domain docs

This repository uses a single-context domain documentation layout. See `docs/agents/domain.md`.

## Testing

Do not allocate Colab GPUs in tests. Use the fakes; a release gets at most two live Colab runs, as described in `DEV.md` under "Live Colab checks".
