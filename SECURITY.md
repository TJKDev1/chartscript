# Security policy

People run ChartScript scripts that others wrote, so a script that escapes its limits is a
security bug even before 1.0.

## Reporting a vulnerability

Please **don't open a public issue**. Report it privately through GitHub's
[security advisories](https://github.com/TJKDev1/chartscript/security/advisories/new).
Include the script, the bars if they matter, and the commit.

We aim to reply within 7 days.

## In scope

- A script that crashes the compiler or the VM, or makes either hang.
- A script that uses memory or time beyond its fuel and size limits.
- A script that reads data it wasn't given: a market that isn't from a `symbol` input, or bars
  from the future in a backtest (LANGUAGE.md §3).
- A script that sends an alert or order outside a `when` block, or a strategy that reaches a live
  broker without the user's opt-in.

Bugs in the sandbox the script runs in belong to
[AChartEngine](https://github.com/TJKDev1/achartengine/security/advisories/new).

## Supported versions

Only the latest commit on `main` is supported until the first release.
