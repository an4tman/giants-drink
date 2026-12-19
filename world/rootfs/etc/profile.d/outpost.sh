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
fi
[ -s "$MAIL" ] && echo "You have mail."
