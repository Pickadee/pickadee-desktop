---
name: verify
description: Checks a change to Pickadee's code before it is committed. Use before every commit of code, and before saying that a change is done.
---

1. From the root of this checkout, run `.\scripts\verify.ps1` in the background (it can take several minutes) and read its table. It picks the checks the changed files need, and records a pass that the commit hook looks for.
2. A check says FAIL: read the log it names, fix the cause, and run it again. If the failure comes from files you didn't change, report it and leave them alone.
3. A visible change: open `data\dev\ui-sweep\latest\proof.html` and look at the screens you touched. Don't approve screenshots yourself: that is for the maintainer.
4. It says REVIEW NEEDED: once the change is finished, stage its new files and have an agent that didn't write it run `/code-review medium`, without telling it what to expect. Give it this checkout's folder and have it check that the review read that one: it can pick another worktree. Fix or answer each finding before the change reaches `main`.
5. Report the table. A line that says NOT TESTED is not a pass: say so.
