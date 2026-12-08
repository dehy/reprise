# Security policy

## Supported versions

Only the latest release, and `main`, receive security fixes.

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately through [GitHub's private vulnerability reporting](https://github.com/dehy/reprise/security/advisories/new).

You will get an answer within a week. Once a fix is released, the advisory is published with credit to you, unless you prefer otherwise.

## Scope

Reprise is a read-only server of public data. The most relevant issues are: denial of service through crafted requests (search queries, huge `inc=` or `offset`), path traversal, memory safety, and anything that lets a request read files outside the snapshot or tamper with snapshot updates.
