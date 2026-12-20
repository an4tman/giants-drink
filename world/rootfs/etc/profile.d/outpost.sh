# outpost: login defaults.

MAIL=/var/mail/$(id -un)
MAILCHECK=0
HISTTIMEFORMAT='%F %T  '
export MAIL

# Only a person at a terminal gets the greeting.
case $- in *i*) ;; *) return 0 ;; esac

if [ "$(id -un)" = nobody ]; then
    echo "Last login: $(date '+%a %b %e %H:%M:%S %Y') on pts/-1"
else
    echo "Last login: Thu Jan  1 00:00:00 1970 from 0.0.0.0"
    # One further line, different from run to run, pointing at one of the oddities. The game
    # writes one for each run (OUTPOST_BANNER). Without it, one of these, chosen from when the
    # machine started so that it is the same for every login of one run.
    if [ -n "$OUTPOST_BANNER" ]; then
        printf '%s\n' "$OUTPOST_BANNER"
    else
    case $(( $(stat -c %Y /proc/1 2>/dev/null || echo 0) % 7 )) in
        0) echo "You have mail." ;;
        1) echo "2 users logged in." ;;
        2) echo "Clock skew detected: one of your files is from the future." ;;
        3) echo "1 job still running since 1970." ;;
        4) echo "You have unsent mail." ;;
        5) echo "No manual entry for you. See nobody(7)." ;;
        6) echo "You are in group 'company'. You are not alone in it." ;;
    esac
    fi
fi
