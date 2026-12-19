# The player's machine. Jane changes it at runtime; this is only the starting state.
# The opening is a quiet machine with wrong details; the planted files live in rootfs/.
FROM debian:stable-slim
# The slim image drops manual pages. Keep the English ones: man is part of the game.
RUN echo 'path-include /usr/share/man/man[1-9]/*' >> /etc/dpkg/dpkg.cfg.d/docker \
 && apt-get update \
 && apt-get install -y --no-install-recommends \
      vim htop less procps python3 file tree nano bash-completion \
      man-db s-nail sudo libnss-myhostname \
 && apt-get install -y --no-install-recommends --reinstall \
      bash coreutils findutils grep sed tar gzip util-linux passwd login \
 && rm -rf /var/lib/apt/lists/*
RUN useradd -m -s /bin/bash player \
 && groupadd company \
 && usermod -a -G company player \
 && usermod -a -G company -d /home/nobody -s /bin/bash nobody
COPY rootfs/ /
RUN sed -i 's/^hosts:.*/hosts:          files myhostname/' /etc/nsswitch.conf \
 && ln -s s-nail /usr/bin/mail \
 && ln -s s-nail /usr/bin/mailx \
 && chmod 755 /usr/local/bin/uname /usr/local/bin/who /usr/local/lib/outpost/rc /usr/local/lib/outpost/session \
 && chmod 440 /etc/sudoers.d/outpost \
 && chown -R nobody:nogroup /home/nobody && chmod 700 /home/nobody && touch -d @6 /home/nobody/.bash_history \
 && chown -R player:player /home/player && chmod 755 /home/player \
 && chmod 600 /home/player/.bash_history && touch -d @6 /home/player/.bash_history \
 && touch -d '2038-01-19 03:14:08 UTC' /home/player/dead.letter \
 && chown root:mail /var/mail && chmod 2775 /var/mail \
 && chown player:mail /var/mail/player && chmod 660 /var/mail/player \
 && touch -d @60 /var/mail/player \
 && touch /run/utmp && chown root:company /run/utmp && chmod 664 /run/utmp \
 && : > /etc/motd \
 && mandb -cq
RUN printf '%s\n' '' '# Shell integration: OSC 133 marks tell the game where prompts start and how commands ended.' '__gd_mark() { printf "\033]133;D;%s\007" "$?"; }' 'PROMPT_COMMAND="__gd_mark${PROMPT_COMMAND:+;$PROMPT_COMMAND}"' 'PS1="\[\033]133;A\007\]$PS1\[\033]133;B\007\]"' 'PS0="\033]133;C\007"' >> /home/player/.bashrc
USER player
WORKDIR /home/player
ENTRYPOINT ["/usr/local/lib/outpost/rc"]
CMD ["bash", "-l"]
