# Login defaults for a machine whose scene is written fresh for each run.

MAIL=/var/mail/$(id -un)
MAILCHECK=0
HISTTIMEFORMAT='%F %T  '
export MAIL

# Only a person at a terminal gets the greeting, and the greeting is the scene's.
case $- in *i*) ;; *) return 0 ;; esac
[ -r /etc/outpost/login ] && cat /etc/outpost/login
