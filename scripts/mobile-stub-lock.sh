# Shared by the iOS and Android test and screenshot scripts.
mobile_stub_lock() {
    python3 - "$1" "$$" "${2:-/tmp/mailrs-stub.lock}" <<'PY'
import fcntl
import os
from pathlib import Path
import sys

action, owner, filename = sys.argv[1:]
path = Path(filename)
# Keep the guard inode in place. Lock only while checking or changing the
# owner, so simulator and stub processes cannot inherit a long-lived lock.
with open(filename + ".guard", "a") as guard:
    fcntl.flock(guard, fcntl.LOCK_EX)
    try:
        holder = path.read_text().strip()
    except FileNotFoundError:
        holder = ""
    if action == "release":
        if holder == owner:
            path.unlink()
    elif action == "claim":
        if holder and holder != owner:
            if not holder.isdecimal() or int(holder) <= 0:
                sys.exit(f"Invalid mobile test stub owner in {path}")
            try:
                os.kill(int(holder), 0)
            except ProcessLookupError:
                pass
            except PermissionError:
                sys.exit(f"The mobile test stub is owned by PID {holder}.")
            else:
                sys.exit(f"The mobile test stub is in use by PID {holder}.")
        path.write_text(owner + "\n")
    else:
        sys.exit(f"Unknown mobile test stub lock operation: {action}")
PY
}

wait_for_mobile_tls_stub() {
    local pid=$1 log=$2 attempt
    for ((attempt=0; attempt<20; attempt++)); do
        kill -0 "$pid" 2>/dev/null || break
        if grep -q "^tls-mail-stub: .* pid=$pid$" "$log" 2>/dev/null; then
            return 0
        fi
        sleep 0.25
    done
    echo "TLS mail test server failed to start. See $log." >&2
    return 1
}
