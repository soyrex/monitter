# Freehand model selection in Monitter

This launch profile extends the Python Freehand 0.1.5 ACP server. Monitter discovers the active Freehand connection’s models through its existing ACP picker. The Linux picker groups the reasoning levels offered by Freehand under each model. Selecting a model and effort between turns updates the Freehand session and persists through reload. Each new chat starts with the connection default. If discovery is offline the adapter offers the saved current model when available. The Fast control switches a supported Sol or Astra model on a ChatGPT connection between standard and priority processing. Speed is saved with the session, independently of reasoning effort. Fast can use more of the plan allowance.

In the Linux GPUI build, open **Agents**, choose a local host, select **Freehand**, and save. The packaged launcher uses the installed Freehand uv or pipx environment. Copy the complete `freehand-acp/` directory alongside the desktop executable when relocating a Linux build.

For a manual uv tool installation on Linux, run these commands from the Monitter checkout to install a private launcher. The isolated interpreter flag keeps the task working directory off Python’s import path.

```sh
python_bin="$(uv tool dir)/freehand-ai/bin/python"
"$python_bin" -IB scripts/freehand-acp/test_models.py
dest="$HOME/.local/lib/monitter/freehand"
mkdir -p "$dest"
temp="$(mktemp "$dest/freehand.XXXXXX")"
{ printf '#!%s -IB\n' "$python_bin"; tail -n +2 scripts/freehand-acp/freehand; } > "$temp"
chmod 755 "$temp" && mv "$temp" "$dest/freehand"
```

In the Freehand agent’s Monitter settings select ACP, set the executable to the absolute path of this launcher, and keep the argument `acp`. Monitter snapshots the launch configuration when it creates a chat. Existing chats with an older saved launch keep that configuration. For a different Freehand installation, substitute the interpreter from that installation and run the test before selecting the launcher.
