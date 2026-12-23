# Security

## Report a problem

Use the [private report form](https://github.com/ayushchandrapatel7051/ReclaimFS/security/advisories/new) on GitHub. Please do not open a public issue.

Include the version or commit, your distribution and filesystem, the steps, and what an attacker gains. Replace private paths and file names.

## What counts

ReclaimFS reads whole disks and can move and remove files, so these matter most:

- Removing, moving or changing anything the user did not approve
- Being led outside the chosen location by a symlink, a mount or a directory that is swapped during a scan
- A file or directory name that is run as code or markup in the terminal, the desktop app or a report
- Any network connection, because ReclaimFS is meant to work offline
- Scan results, which contain private file names, becoming readable for other users of the machine
- The web page inside the desktop app reaching more than the commands it is given

A wrong size or a bad recommendation is an ordinary bug unless it leads to one of these. Use a normal issue for it.

## Supported versions

Fixes go to `main` and into the next release. Only the newest release is supported, so update before you report a problem. Until v0.1 is released there is only `main`.
