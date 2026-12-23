# Every process in the machine but this one, for `machine.rs`. Perl, because every Debian has it and it needs one
# process for all of them; not `ps`, because scenes like to put a lying `ps` in its place.
# Fields are parted by \x1f and processes by \x1e; the arguments keep the \0 between them.
for my $dir (glob "/proc/[0-9]*") {
    next if $dir eq "/proc/$$";
    open my $file, "<", "$dir/stat" or next;
    my $line = do { local $/; <$file> } // next;
    # The name in brackets may hold anything, so count from the last bracket.
    my @stat = split / /, ($line =~ /^.*\) (.*)/s)[0] // next;
    open $file, "<", "$dir/cmdline" or next;
    my $command = do { local $/; <$file> };
    next unless defined $command && length $command;    # A zombie has none.
    my ($uid, $gid) = (stat $dir)[4, 5];
    # Root in a container may not see where another user's process is; that user may.
    $) = "$gid $gid"; $> = $uid;
    my $where = readlink("$dir/cwd") // "";
    $> = 0; $) = "0 0";
    my $user = getpwuid($uid) // $uid;
    print join("\x1f", $dir =~ /(\d+)$/, @stat[1 .. 4, 19], $user, $where, $command), "\x1e";
}
