# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in **Görev**, please do **not** open a public issue.

Instead, report it privately via GitHub Security Advisories (**Security → Advisories → Report a vulnerability**) or contact the maintainer directly. Please include:

- A description of the vulnerability
- Steps to reproduce or a proof of concept
- Any suggested fix if available

We will acknowledge receipt and work on a fix as promptly as possible.

## Scope Notes

Görev runs as an unprivileged user process and only signals processes owned by the invoking user (it never uses `sudo`, SUID, or privileged daemons).
