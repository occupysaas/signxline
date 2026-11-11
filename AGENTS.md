# Repository agent rules

These rules apply to AI coding agents working in this repository, and to
the people directing them.

## Long-running test suites

Adapted, in our own words, from the section of the same name in zeroauthy's
`AGENTS.md` (https://github.com/occupysaas/zeroauthy, Apache-2.0).

These rules cover full test suites and any other test command expected to
run for more than a few minutes, such as `make test-pg`.

- Start the command once. Send its output to a log file, and keep its
  process handle and exit status.
- Wait for it to finish with a completion notification or a blocking wait.
  If polling can't be avoided, check at most once every 15 minutes.
- One agent monitors a run. Other agents, including the controller, don't
  poll the process, read its logs, or ask the monitor for routine updates.
- Report completion, a change of stage or an actionable failure as soon as
  it is known. Routine progress messages aren't needed. Answering a status
  check the user asked for is fine.
- Don't rerun a suite because it is quiet or slow. Investigate only after
  a recorded failure, a timeout, or evidence that the process has stopped.
- Keep the commands, logs, exit codes, failures and skips for the final
  report. Never report a skipped test as passing. Don't fill waiting time
  with extra reviews or audits unless the user asks.

These rules apply to delegated agents as well as the controller. They
change how often a run is checked. They don't change what must be tested
or how accurately results are reported.

## DocuSign

Never observe a DocuSign account, service, web app or signing page without
the maintainer's recorded authorisation. The default sources are public
documentation, the published specs and the MIT-licensed SDKs only. See
[CLEAN_ROOM.md](CLEAN_ROOM.md), "Behaviour testing against a DocuSign
developer account".
