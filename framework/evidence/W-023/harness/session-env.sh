# Source this from SSH commands that need the graphical user session.
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
eval "$(systemctl --user show-environment 2>/dev/null | grep -E '^(DBUS_SESSION_BUS_ADDRESS|WAYLAND_DISPLAY|DISPLAY|XDG_CURRENT_DESKTOP)=' || true)"
export WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}"
export DISPLAY="${DISPLAY:-:0}"
