# rep.pl file edits: blocks "<<<<\nold\n====\nnew\n>>>>\n"; each old must occur once.
my ($f,$e)=@ARGV; local $/; open F,'<',$f or die; binmode F; my $s=<F>; close F; open E,'<',$e or die; binmode E; my $t=<E>; close E;
my $crlf = $s =~ s/\r\n/\n/g; my $n=0; my $bad=0;
while($t =~ /^<<<<\n(.*?)\n====\n(.*?)\n?>>>>$/msg){ my($o,$w)=($1,$2); my $i=index($s,$o); if($i<0){print "NOT FOUND: ".substr($o,0,120)."\n";$bad=1;next} if(index($s,$o,$i+1)>=0){print "TWICE: ".substr($o,0,120)."\n";$bad=1;next} substr($s,$i,length $o)=$w; $n++ }
exit 1 if $bad; $s =~ s/\n/\r\n/g if $crlf; open F,'>',$f or die; binmode F; print F $s; print "$f: $n\n";
