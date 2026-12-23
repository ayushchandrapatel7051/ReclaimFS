The command of ReclaimFS, without the desktop app.

  reclaimfs --help

To install it for yourself:

  install -Dm755 reclaimfs ~/.local/bin/reclaimfs
  install -Dm644 reclaimfs.1 ~/.local/share/man/man1/reclaimfs.1
  install -Dm644 completions/reclaimfs.bash ~/.local/share/bash-completion/completions/reclaimfs
  install -Dm644 completions/reclaimfs.fish ~/.config/fish/completions/reclaimfs.fish

completions/_reclaimfs is for zsh: put it in a folder of your fpath.

https://github.com/ayushchandrapatel7051/ReclaimFS
