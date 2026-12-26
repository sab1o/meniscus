# Writes crates/panels/data/emoji.txt out of Unicode's own files, in a folder: test.txt (emoji-test.txt),
# a_en.xml, a_fr.xml (CLDR common/annotations) and d_en.xml, d_fr.xml (annotationsDerived).
#   perl dev/emoji.pl <folder> [newest version of emojis, 17.0]
use strict; use warnings; use utf8; use Unicode::Normalize; use open qw(:std :utf8);
my ($at, $newest) = (@ARGV, '17.0');
my %head = ('Smileys & Emotion' => 'smileys', 'People & Body' => 'people', 'Animals & Nature' => 'animals', 'Food & Drink' => 'food',
    'Travel & Places' => 'travel', 'Activities' => 'activities', 'Objects' => 'objects', 'Symbols' => 'signs', 'Flags' => 'flags');
sub bare { $_[0] =~ s/\x{FE0F}//gr }
sub plain { my $s = NFD(lc $_[0]); $s =~ s/\p{Mn}//g; $s =~ s/œ/oe/g; $s =~ s/æ/ae/g; $s }
my (%name, %words);
for my $l ('en', 'fr') { for my $f ("d_$l", "a_$l") {
    open my $in, '<:utf8', "$at/$f.xml" or die "$f: $!";
    while (<$in>) {
        my ($c, $name, $says) = /<annotation cp="([^"]+)"( type="tts")?[^>]*>([^<]*)</ or next;
        $says =~ s/&amp;/&/g; $says =~ s/&quot;/"/g; $says =~ s/&lt;/</g; $says =~ s/&gt;/>/g;
        next if $says eq '↑↑↑';
        if ($name) { $name{$l}{bare($c)} = $says } else { $words{$l}{bare($c)} = $says }
    }
} }
my (@all, %there, $group);
open my $in, '<:utf8', "$at/test.txt" or die $!;
while (<$in>) {
    $group = $head{$1} if /^# group: (.+?)\s*$/;
    my ($codes, $v) = /^([0-9A-F ]+?)\s*; fully-qualified\s*# \S+ E([\d.]+)/ or next;
    my $c = join '', map { chr hex } split ' ', $codes;
    $there{$c} = 1;
    push @all, [$group, $c] if $group && $v <= $newest && $c !~ /[\x{1F3FB}-\x{1F3FF}]/;
}
open my $out, '>:raw:utf8', 'crates/panels/data/emoji.txt' or die $!;
my ($last, $n) = ('', 0);
for (@all) {
    my ($g, $c) = @$_;
    print $out "#$g\n" if $g ne $last; $last = $g;
    my ($first, $rest) = $c =~ /^(.)\x{FE0F}?(.*)$/;
    my $toned = "$first\x{1F3FB}$rest";
    my $tones = $there{"$toned\x{1F3FB}"} ? 2 : $there{$toned} ? 1 : 0;
    my ($en, $fr) = map { $name{$_}{bare($c)} // die "no name: $c" } 'en', 'fr';
    my %named = map { $_ => 1 } grep { length } split /[^\w]+/, plain("$en $fr");
    my %more = map { $_ => 1 } grep { length && !$named{$_} } split /[^\w]+/, plain(join ' ', map { $words{$_}{bare($c)} // '' } 'en', 'fr');
    print $out join("\t", $c, $tones, $en, $fr, join ' ', sort keys %more), "\n"; $n++;
}
print "$n emojis\n";
