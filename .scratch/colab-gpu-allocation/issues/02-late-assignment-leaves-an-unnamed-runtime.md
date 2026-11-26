# A late Colab assignment leaves an unnamed T4 running

Status: needs-triage

## Problem

On 2026-11-25, two live queue runs from the GPUI branch (`pudu-transcript transcribe --json uno.mp3 dos.m4a`) each failed in `allocating` after about 5 minutes and 15 seconds with "Timed out waiting for Colab to confirm a T4 runtime." The first run left no session. After the second, `colab sessions` listed `[?] gpu-t4-s-usw1b1-31k2yu06bigki | Hardware: T4`, a runtime with no local session record. `~/.config/colab-cli/colab.log` shows the retry `POST /tun/m/assign` at 15:48:10 and the assignment listed by `GET /tun/m/assignments` at 15:50:57, after `colab new` had given up.

The job behaved as designed: the named `colab stop` found no session, and the cleanup warning told the person to run `colab sessions` and check Colab's session manager. The runtime still held a T4 against the account's quota until it was released by hand.

## How it was released

`colab stop` refreshes a stored session's URL and token from `list_assignments()` by endpoint (`common.py`, `get_session`, at `79cd126`). Adding `{"name": N, "token": "", "url": "", "endpoint": E}` under `N` in `~/.config/colab-cli/sessions.json` and running `colab stop -s N` called `unassign(E)`. Afterwards `colab sessions` reported no active sessions.

## Options

- After an uncertain allocation failure, poll `colab sessions` for a few minutes for an unnamed endpoint that was not listed before `colab new`, and release it the same way. This depends on the CLI's private `sessions.json` format and could release a runtime the person opened in a browser during the same minutes, so it needs a narrow window and a clear log line.
- Ask upstream for `colab stop --endpoint` or for `new` to adopt a late assignment after its retries end.
- Keep the warning and add a "Release it" action in the desktop app that lists unnamed runtimes and confirms before stopping one.

## Comments

### 2026-11-26: the CLI gave up on assign requests Colab was still holding

Five live allocations on 2026-11-25 and 2026-11-26, all with `COLAB_CLI_REQUEST_TIMEOUT=150` and one retry, except the last:

| Run | First POST | Retry POST | Result |
| --- | --- | --- | --- |
| CLI queue, 11-25 | timed out | timed out | failed, no session left |
| CLI queue, 11-25 | timed out | 15:48:10, timed out | failed; unnamed T4 listed at 15:50:57, 167 s after the retry |
| CLI queue, 11-26 11:29 | timed out | 11:31:59, answered at once | completed |
| Desktop queue, 11-26 11:59 | timed out | 12:01:59, timed out | failed; unnamed T4 `gpu-t4-s-usw1b2-2fkibunjdmk07` appeared afterwards and was released by hand |
| Desktop queue, 11-26 12:15, 300 s requests | 12:15:03, answered 200 OK at 12:18:18 (195 s) | not needed | completed |

Colab holds the assign POST until a T4 is ready and then answers with it. A request that times out first still produces the runtime, and the Colab CLI does not check for it after its last retry. `src/job/runtime.rs` now gives each request 300 seconds, as the Colab CLI's own documentation suggests for slow allocations. The 12:15 run would have timed out at 150 seconds.

An assignment that takes longer than both 300-second requests can still leave an unnamed runtime, so the options above remain open.
