#!/usr/bin/env bash
# Finds what must not be in the public tree: paths and names of one machine, one person or one
# employer, and email addresses. Prints `path:line: match` for each one that no line of
# public-scan.allow (beside this script) covers, and exits 1 if there is any.
#
#   scripts/public-scan.sh [--tree]   every tracked file of the repository in the current directory
#   scripts/public-scan.sh --diff     only the lines that the uncommitted changes add
#   scripts/public-scan.sh --history  every commit message and added line of every ref, each
#                                     match prefixed with its commit
set -euo pipefail
allow=$(cd "$(dirname "$0")" && pwd)/public-scan.allow
cd "$(git rev-parse --show-toplevel)"

scan='
    BEGIN {
        ($mode, $allow) = splice @ARGV, 0, 2;
        open my $file, "<", $allow or die "$allow: $!\n";
        @allowed = map { /^(.*?)\s+#/ ? qr/$1/ : die "$allow: no reason: $_" } <$file>;
        @forms = (
            qr{\\?/Users\\?/}, qr{\\{1,2}Users\\{1,2}}, qr{\\?/home\\?/[A-Za-z0-9._-]+\\?/},
            qr{/Volumes/}, qr{/private/tmp}, qr{~/\.claude},
            qr{(?:~|\$HOME|\$\{HOME\})/(?:Repositories|secrets|\.ssh)\b},
            qr{(?:127\.0\.0\.1|localhost):8091},
            qr{\b(?:worktree|agent-tool)\b}i, qr{\bTOOL_\w*}, qr{examplecorp|ryan[. ]?chan}i, qr{demo[ -]stack}i,
            qr{(?<=the )T9\b|\bT9(?= drive| disk)}i, qr{\b(?:Taiwan|TWD)\b},
            # The repository has a deploy/.env.production of its own; one under a home is private.
            qr{(?:~|\$HOME|/home/)[^\s"\x27`]*\.env\.production},
        );
    }
    sub report {
        my ($path, $line, $match) = @_;
        my $found = "$path:$line: $match";
        return if grep { $found =~ $_ } @allowed;
        print $commit ? "$commit $found\n" : "$found\n";
        $failed = 1;
    }
    sub scan {
        my ($path, $line, $text) = @_;
        for my $form (@forms) {
            report($path, $line, $&) while $text =~ /$form/g;
        }
        while ($text =~ /[A-Za-z0-9._%+-]+\@([A-Za-z0-9.-]+\.[A-Za-z]{2,})/g) {
            my ($email, $domain, $before) = ($&, $1, $`);
            # Not addresses of anyone: reserved domains, git@host:path, and the user of a URL.
            next if $domain =~ /(?:^|\.)(?:example\.(?:com|org|net)|example|invalid|test)$/i
                or $email =~ /^git\@/ or $before =~ m{://[^/\s"\x27`]*$};
            report($path, $line, $email);
        }
    }
    if ($mode ne "--tree") {
        while (<STDIN>) {
            # Only --history has these two: a commit, then its message indented by a space.
            if (/^\x01(\S+)/) { ($commit, $path, $line) = ($1, "message", 1) }
            elsif (/^ (.*)/) { scan($path, $line++, $1) }
            elsif (/^\+\+\+ (?:b\/)?(.*?)\t?$/) { $path = $1 }
            elsif (/^\@\@ \S+ \+(\d+)/) { $line = $1 }
            elsif (/^\+(.*)/) { scan($path, $line++, $1) }
        }
    } else {
        local $/ = "\0";
        chomp(my @paths = <STDIN>);
        $/ = "\n";
        for my $path (@paths) {
            if (-l $path) { scan($path, 1, readlink $path); next }
            open my $file, "<", $path or next; # deleted, not yet committed
            my @lines = <$file>;
            next if grep { /\0/ } @lines; # binary
            my $line = 0;
            scan($path, ++$line, $_) for @lines;
        }
    }
    exit($failed ? 1 : 0);
'

case ${1:---tree} in
    --tree) git ls-files -z | perl -e "$scan" -- --tree "$allow" ;;
    --diff) git diff -U0 --no-color --no-ext-diff --src-prefix=a/ --dst-prefix=b/ HEAD |
        perl -e "$scan" -- --diff "$allow" ;;
    --history) git log --all --diff-merges=first-parent -p -U0 --no-color --no-ext-diff \
        --src-prefix=a/ --dst-prefix=b/ --format='%x01%h%n%w(0,1,1)%B' |
        perl -e "$scan" -- --history "$allow" ;;
    *) echo "usage: public-scan.sh [--tree|--diff|--history]" >&2; exit 2 ;;
esac
