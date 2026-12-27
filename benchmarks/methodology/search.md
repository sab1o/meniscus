# Search

One lookup in an index that is open already: from the words to the 50 best hits. It is the engine alone. From the key to the
screen it takes longer, and that is not measured here.

- **Thirty questions**, always the same: one letter, two, three, common words, rare ones, endings, a whole name, several words, mistakes, and
  what is not there. In each round they are asked in another order. The first round is told apart, the twenty others make the figures.
- **Two drives.** One is made up, 2.4 million names, 300,000 of them folders, the same on every PC. Its answers are compared with a plain look at
  every name: all words have to be in what is found, and as much has to be found as there is, up to 50. The other is what is really
  on the drives of this PC. Of those only the numbers are written down: how many names, how many hits. Never a name.
- **Seeing what changed** on the drive since the last question comes before each lookup, and is told apart. For the made-up drive there
  is nothing to see.
- **Opening** the index maps its file. Right after writing it, Windows has that in memory: this is no first search after the PC started.
- **Writing** it means reading all folders of all NTFS drives, five times over. It is written to a temporary folder, not over the index that
  the installed Meniscus has.

**Next to `dir /s`.** Three of the thirty words are also looked for with `dir /s /b /a C:\*word*`, what every Windows has for finding a name
without an index, on every NTFS drive. A first round, with the folders not in memory yet, is not counted. Its output goes nowhere, so nothing but
the looking is timed. The two do not do the same: `dir` reads every folder and finds all there is, an index has done that beforehand and gives the 50
best. It is the comparison others make as well.

`crates/seek/src/measure.rs`, or `dev\benchmark.ps1 -Only search`.
