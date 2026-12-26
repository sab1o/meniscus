# Security

Meniscus reads keys, shows your files and updates itself. A hole in it matters.

## Tell us about one

**Not in a public issue.** If this page has a button **Report a vulnerability** ([Security, Advisories](https://github.com/sab1o/meniscus/security/advisories)), use it: only the
owner sees what you write.

If it does not, open an issue that says only that you found something and want to tell it in private. No details, no steps.

What helps: the version from Settings, About, what somebody could do with it, and the steps to see it.

## Which versions

Only the newest release gets fixes. There are no fixed times for them: one person makes this.

## How updates are kept safe

An installed Meniscus takes an update only from the releases of this project, only when its list is signed with our key, and only when the setup has the size and the SHA-256 from
that list. [More](docs/INSTALLATION.md#updates).

The setup has no Windows certificate yet, so for the first download [compare its SHA-256](docs/INSTALLATION.md#check-the-setup).

## Not a hole

- Programs that run as you can read your settings and the index of file names. So can they read your files.
- SmartScreen warns about the setup. That is right as long as it has no certificate.
