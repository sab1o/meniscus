// The two charts of the README: `node dev/charts.js` writes media/windows.svg and media/winrust.svg.
const fs = require("fs"), path = require("path");
const [ground, card, line, ink, soft, blue, grey] = ["#0e1217", "#151b22", "#262e38", "#f2f5f8", "#9aa5b1", "#3987e5", "#59636f"];
const W = 1200, PAD = 44, GAP = 20, CW = (W - 2 * PAD - GAP) / 2;
const text = (x, y, size, fill, words, more = "") => `<text x="${x}" y="${y}" font-size="${size}" fill="${fill}" ${more}>${words}</text>`;

function chart(file, title, under, foot, cards, label) {
  const rows = cards[0].bars.length, CH = 84 + rows * 44, H = 142 + Math.ceil(cards.length / 2) * (CH + GAP) + 34;
  let s = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" role="img" aria-label="${label}" font-family="'Segoe UI Variable Display','Segoe UI',-apple-system,BlinkMacSystemFont,Inter,Roboto,'Helvetica Neue',Arial,sans-serif">
<title>${label}</title><rect width="${W}" height="${H}" rx="22" fill="${ground}"/>`;
  s += text(PAD, 70, 34, ink, title, 'font-weight="700"') + text(PAD, 104, 17, soft, under);
  cards.forEach((c, i) => {
    const x = PAD + (i % 2) * (CW + GAP), y = 134 + Math.floor(i / 2) * (CH + GAP);
    s += `<rect x="${x + 0.5}" y="${y + 0.5}" width="${CW - 1}" height="${CH - 1}" rx="16" fill="${card}" stroke="${line}"/>`;
    s += text(x + 24, y + 40, 20, ink, c.what, 'font-weight="600"');
    const w = c.times.length * 8.6 + 26;
    s += `<rect x="${x + CW - 20 - w}" y="${y + 19}" width="${w}" height="30" rx="15" fill="${blue}" fill-opacity=".18"/>` + text(x + CW - 20 - w / 2, y + 40, 16, ink, c.times, 'font-weight="600" text-anchor="middle"');
    const from = x + 172, room = CW - 172 - 104, most = Math.max(...c.bars.map((b) => b[1]));
    c.bars.forEach(([who, n, said], k) => {
      const ours = who === "Meniscus", top = y + 68 + k * 44, long = Math.max(4, (room * n) / most), r = Math.min(4, long / 2);
      s += text(from - 14, top + 21, 16, ours ? ink : soft, who, `text-anchor="end"${ours ? ' font-weight="600"' : ""}`);
      // Round where the value ends, straight where it begins.
      s += `<path d="M${from} ${top + 5}h${long - r}a${r} ${r} 0 0 1 ${r} ${r}v${22 - 2 * r}a${r} ${r} 0 0 1 -${r} ${r}h-${long - r}z" fill="${ours ? blue : grey}"/>`;
      s += text(from + long + 12, top + 21, 16, ours ? ink : soft, said, ours ? 'font-weight="600"' : "");
    });
  });
  s += text(PAD, H - 26, 14.5, soft, foot) + "</svg>\n";
  fs.writeFileSync(path.join(__dirname, "../media", file), s);
}

chart("windows.svg", "Next to Windows", "Ryzen 7 9700X, one SSD, Windows 11, Defender on. Shorter is better.",
  "Medians; Compress-Archive ran once. Explorer: the copying that Windows itself does. Our ZIP is half as large again.",
  [
    { what: "Copy 10,000 small files", times: "15× faster", bars: [["Explorer", 21.4, "21.4 s"], ["robocopy /MT:16", 2.07, "2.1 s"], ["Meniscus", 1.42, "1.4 s"]] },
    { what: "Pack 5,000 files into a ZIP", times: "54× faster", bars: [["Compress-Archive", 7.58, "7.6 s"], ["tar", 4.48, "4.5 s"], ["Meniscus", 0.14, "0.14 s"]] },
  ], "Next to Windows. Copy 10,000 small files: Explorer 21.4 s, robocopy 2.1 s, Meniscus 1.4 s. Pack 5,000 files into a ZIP: Compress-Archive 7.6 s, tar 4.5 s, Meniscus 0.14 s.");

chart("winrust.svg", "Next to WinRust", "Their published times, from their own PC, on which Windows itself took 1.5 to 6 times as long as on ours. Shorter is better.",
  "Search: names on all of C:, both from an index made before. Theirs stays in memory, ours is a file that is only mapped while you search.",
  [
    { what: "Search all of C:", times: "45 → 1.5 ms", bars: [["WinRust", 45, "45 ms"], ["Meniscus", 1.5, "1.5 ms"]] },
    { what: "Copy 5,000 files, 160 MB", times: "2.3 → 0.72 s", bars: [["WinRust", 2.3, "2.3 s"], ["Meniscus", 0.72, "0.72 s"]] },
    { what: "Pack 5,000 files into a ZIP", times: "0.75 → 0.14 s", bars: [["WinRust", 0.75, "0.75 s"], ["Meniscus", 0.14, "0.14 s"]] },
    { what: "Copy one file of 1 GB", times: "0.60 → 0.24 s", bars: [["WinRust", 0.6, "0.60 s"], ["Meniscus", 0.24, "0.24 s"]] },
  ], "Next to WinRust. Search all of C: 45 ms, Meniscus 1.5 ms. Copy 5,000 files: 2.3 s, Meniscus 0.72 s. Pack 5,000 files into a ZIP: 0.75 s, Meniscus 0.14 s. Copy one file of 1 GB: 0.60 s, Meniscus 0.24 s.");
