# GPU allocation dies after 120 seconds with a raw traceback

Status: resolved

## Problem

On 2026-11-24, after one successful job at 15:01, three `pudu-transcript transcribe --language en` runs (16:40, 16:43, 16:46) each failed in the `allocating` stage after about two minutes. `colab new -s <session> --gpu T4` exited with an unhandled `requests.exceptions.ReadTimeout` (`Read timed out. (read timeout=120)`) raised from `Client.assign` → `_post_assignment`. The job reported the CLI's ~60-line Rich traceback as its error. Cleanup ran `colab stop -s <session>`, which answered `Session ... not found`. `colab sessions` afterwards showed no active sessions.

## Cause

- The 120 seconds is google-auth's `AuthorizedSession` default request timeout. The pinned Colab CLI (`1bdb55b`) sends the allocation POST once, with no retry, and does not handle `ReadTimeout`.
- A timed-out POST is uncertain. Colab may still assign the VM after the client gives up, leaving the CLI without the local record required for a named stop.
- The trace contains no explicit quota or entitlement refusal. A read timeout alone cannot distinguish provisioning delay, capacity pressure, and transport trouble. The backend can return HTTP 400 for a rejected accelerator or HTTP 412 for too many assignments or a temporary usage or capacity limit.

## Upstream fix

`googlecolab/google-colab-cli` `79cd126383e72b1e911f20b7030e4247f7861704` (#172, 2026-10-15) retries allocation POSTs on `ReadTimeout` and HTTP 502/503/504, up to `COLAB_CLI_ASSIGN_RETRIES` times (default 3), waiting `COLAB_CLI_RETRY_BACKOFF * 2**attempt` seconds (default 10). Before each retry it reconciles the uncertain POST with a GET on the same notebook hash, so a late assignment is adopted instead of orphaned. `COLAB_CLI_REQUEST_TIMEOUT` sets the request timeout.

Pin `79cd126`, not v0.8.0. `7141f9d` (#182, 2026-10-29, released in v0.8.0) moves OAuth tokens from `~/.config/colab-cli/token.json` into the OS keyring and deletes the file after migrating. That needs a working keyring backend inside the PyInstaller binary and inside the Windows WSL distribution, and it belongs in its own issue. v0.8.0 also turns `exec --timeout` into an idle limit. At `79cd126`, the token file, `whoami`, and `exec --timeout` behave as in the pinned revision.

## Plan

1. Set `COLAB_CLI_COMMIT` to `79cd126383e72b1e911f20b7030e4247f7861704` and update `COLAB_BUILD_VERSION` in `sidecars.lock`, then rebuild with `scripts/package-sidecars.sh`, which rewrites `colab.build.json`.
2. Give `colab new` an allocation deadline that covers the CLI's retries. Set the request timeout to 150 seconds, the retry count to one, and the backoff to 10 seconds for `new`. The initial GET, two POSTs, and recovery GET plus backoff take up to 610 seconds on paper. Add 50 seconds of process headroom for an 11-minute deadline.
3. When allocation still fails on a read timeout, report that Colab did not confirm a T4 runtime in time and ask the user to check active sessions before retrying. If the named stop reports a missing session, include the resolved `colab sessions` command in the cleanup warning.
4. In the agent skill, treat an allocation failure as a stop: report it to the user instead of retrying.
5. Verify with unit tests for the deadline and the error message, a fake `colab` whose `new` sleeps past the deadline, and offline package smoke tests. A live authenticated allocation is out of scope.

## Comments

- 2026-11-24. Pinned Colab CLI to `79cd126383e72b1e911f20b7030e4247f7861704` and rebuilt the Linux package. The frozen dependency is the upstream lock's `jupyter-kernel-client` 0.8.0 fork. The Colab binary SHA-256 is `41cc67cda4fc86fff5f6584b2020d0c5a94d9154ec95002a74a186c4c6b15147`. The version and all requested help commands passed offline.
- Allocation uses a 150-second request timeout, one retry, a 10-second backoff, and a 660-second process deadline. Windows passes the settings inside WSL. A terminal timeout or gateway failure has a concise error, and a missing named session after a timeout gives the user session inspection instructions. Cleanup makes one named stop attempt with its existing 90-second budget.
- Formatting, Clippy, and all 29 Rust tests passed. Fake sidecars covered deadline, cancellation, allocation diagnostics, environment forwarding, cleanup, CLI JSON output, and desktop state. The embedded skill and docs explain what to do after an allocation failure. macOS pin consumption and the Windows Linux-sidecar manifest handoff were checked statically. The host could not build macOS or Windows packages and did not have PowerShell. A live authenticated run was out of scope.
- Follow-up review. Exhausted gateway errors now warn when named cleanup cannot confirm release, and fallback diagnostics skip PyInstaller footers. Formatting, Clippy without warnings, and all 30 tests passed.
