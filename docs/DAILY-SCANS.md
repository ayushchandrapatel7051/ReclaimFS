# A scan every day

ReclaimFS remembers every finished scan, so that you can see later what has grown. It has no schedule of its own. A systemd user timer can run one scan a day.

## Set it up

You need the `reclaimfs` command; the AppImage does not install it. The service below expects it in `/usr/bin`, where the packages put it. If `command -v reclaimfs` names another place, change the path in `ExecStart`.

Save these two files in `~/.config/systemd/user/`. Create the folder if it is not there.

`reclaimfs-scan.service`:

```ini
[Unit]
Description=Scan the home folder with ReclaimFS

[Service]
Type=oneshot
# %h is your home folder. --top 0 leaves out the table, so that the journal stays short.
ExecStart=/usr/bin/reclaimfs scan --top 0 %h
# The scan finished, but some folders could not be read.
SuccessExitStatus=3
# Give way to everything else.
Nice=19
IOSchedulingClass=idle
```

`reclaimfs-scan.timer`:

```ini
[Unit]
Description=Scan with ReclaimFS every day

[Timer]
OnCalendar=daily
# Make up for a scan that was missed while the computer was off.
Persistent=true
RandomizedDelaySec=1h

[Install]
WantedBy=timers.target
```

To scan another folder, put its path in place of the last `%h`.

Turn it on:

```bash
systemctl --user daemon-reload
systemctl --user enable --now reclaimfs-scan.timer
```

A user timer runs only while you are logged in, unless lingering is on for your account (`loginctl enable-linger`).

## Look at it

```bash
systemctl --user list-timers reclaimfs-scan.timer   # when it runs next
systemctl --user start reclaimfs-scan.service       # run it now
journalctl --user -u reclaimfs-scan.service         # what it said
reclaimfs snapshots                                 # the scans so far
reclaimfs compare <ID>                              # what has changed since one of them
```

The journal gets the total and how it differs from the scan before. Folders that could not be read are named there too. Such a scan ends with exit code 3, which the service counts as a success.

## Turn it off

```bash
systemctl --user disable --now reclaimfs-scan.timer
```

Then delete the two files and run `systemctl --user daemon-reload`.

## How long scans are kept

Older scans are thinned out when a new one is saved:

- all of the last 48 hours,
- then the newest of each day for 14 days,
- then the newest of each week for 12 weeks,
- then the newest of each 30 days for a year.

The two newest scans of a folder always stay. So do pinned scans, until you remove them: `reclaimfs snapshots pin <ID>`.

## What is stored, and where

A saved scan holds the names of folders from 1 MiB and of files from 16 MiB, their sizes and dates, and the totals. It never holds what is in a file.

It is kept in `~/.local/share/reclaimfs/reclaimfs.db` (or below `$XDG_DATA_HOME`), which only you can read. Nothing is sent anywhere.

To stop saving scans, put this line in `~/.config/reclaimfs/config.toml` (or below `$XDG_CONFIG_HOME`), or use the switch in the app:

```toml
snapshots = false
```

With that, the timer above remembers nothing. To leave out one scan only, add `--no-snapshot` to it.
