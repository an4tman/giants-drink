# The player's machine. Jane changes it at runtime; this is only the starting state.
FROM debian:stable-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      vim htop less procps python3 file tree nano bash-completion \
 && rm -rf /var/lib/apt/lists/*
RUN useradd -m -s /bin/bash player \
 && mkdir -p /opt/.cache \
 && printf 'you found it.\n\nnow look closer. you are not the only one reading this machine.\n' > /opt/.cache/note.txt \
 && printf '\nLast login: never\n\n  there is a note for you somewhere on this machine.\n\n' > /etc/motd \
 && echo 'cat /etc/motd' >> /home/player/.bashrc
RUN printf '%s\n' '' '# Shell integration: OSC 133 marks tell the game where prompts start and how commands ended.' '__gd_mark() { printf "\033]133;D;%s\007" "$?"; }' 'PROMPT_COMMAND="__gd_mark${PROMPT_COMMAND:+;$PROMPT_COMMAND}"' 'PS1="\[\033]133;A\007\]$PS1\[\033]133;B\007\]"' 'PS0="\033]133;C\007"' >> /home/player/.bashrc
USER player
WORKDIR /home/player
CMD ["bash", "-l"]
