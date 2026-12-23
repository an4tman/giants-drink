# The player's machine, in two stages.
#
#   blank  an ordinary machine with nothing planted. The game writes a new scene for each run
#          and builds it in here before the player's prompt appears.
#            docker build --target blank -t giants-drink-world:blank world
#   stock  (the default) the blank machine plus one hand-made scene, used when no scene can
#          be written: no credentials, or Jane switched off.
#            docker build -t giants-drink-world world
FROM debian:stable-slim AS blank
# The slim image drops manual pages. Keep the English ones: man is part of the game.
RUN echo 'path-include /usr/share/man/man[1-9]/*' >> /etc/dpkg/dpkg.cfg.d/docker \
 && apt-get update \
 && apt-get install -y --no-install-recommends \
      vim htop less procps python3 file tree nano bash-completion \
      man-db s-nail sudo libnss-myhostname wamerican \
 && apt-get install -y --no-install-recommends --reinstall \
      bash coreutils findutils grep sed tar gzip util-linux passwd login \
 && rm -rf /var/lib/apt/lists/*
RUN useradd -m -s /bin/bash player
COPY base/ /
RUN sed -i 's/^hosts:.*/hosts:          files myhostname/' /etc/nsswitch.conf \
 && ln -s s-nail /usr/bin/mail \
 && ln -s s-nail /usr/bin/mailx \
 && chmod 755 /usr/local/lib/outpost/rc \
 && chown root:mail /var/mail && chmod 3777 /var/mail \
 && mkdir -p /etc/cron.d \
 && : > /etc/motd
RUN printf '%s\n' '' '# Shell integration: OSC 133 marks tell the game where prompts start and how commands ended.' '__gd_mark() { printf "\033]133;D;%s\007" "$?"; }' 'PROMPT_COMMAND="__gd_mark${PROMPT_COMMAND:+;$PROMPT_COMMAND}"' 'PS1="\[\033]133;A\007\]$PS1\[\033]133;B\007\]"' 'PS0="\033]133;C\007"' >> /home/player/.bashrc
USER player
WORKDIR /home/player
ENTRYPOINT ["/usr/local/lib/outpost/rc"]
CMD ["bash", "-l"]

# The hand-made scene: a quiet machine with wrong details, all pointing at the user nobody.
# The planted files live in rootfs/.
FROM blank AS stock
USER root
RUN groupadd company \
 && usermod -a -G company player \
 && usermod -a -G company -d /home/nobody -s /bin/bash nobody
COPY rootfs/ /
RUN chmod 755 /usr/local/bin/uname /usr/local/bin/who /usr/local/lib/outpost/rc /usr/local/lib/outpost/session \
 && chmod 440 /etc/sudoers.d/outpost \
 && chown -R nobody:nogroup /home/nobody && chmod 700 /home/nobody && touch -d @6 /home/nobody/.bash_history \
 && chown -R player:player /home/player && chmod 755 /home/player \
 && chmod 600 /home/player/.bash_history && touch -d @6 /home/player/.bash_history \
 && touch -d '2038-01-19 03:14:08 UTC' /home/player/dead.letter \
 && chown root:mail /var/mail && chmod 3777 /var/mail && chown player:mail /var/mail/player && chmod 660 /var/mail/player \
 && touch -d @60 /var/mail/player \
 && touch /run/utmp && chown root:company /run/utmp && chmod 664 /run/utmp \
 && mandb -cq
USER player
WORKDIR /home/player
ENTRYPOINT ["/usr/local/lib/outpost/rc"]
CMD ["bash", "-l"]
