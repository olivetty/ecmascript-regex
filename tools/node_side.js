// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT
//
// Node's side of tools/compare_with_node.py: reads cases (flags, pattern units, subject units, start: tab separated) from
// the file given and writes the answers in the format of `examples/lines.rs` to the second file. `d` gives the groups'
// offsets; `g` is added so that `lastIndex` is the start (a sticky pattern has it already).
const fs = require('fs');
function str(csv) { return csv === '' ? '' : String.fromCharCode(...csv.split(',').map(Number)); }
const lines = fs.readFileSync(process.argv[2], 'utf8').split('\n');
const out = [];
for (const line of lines) {
  if (line === '') continue;
  const [flags, p, s, start] = line.split('\t');
  let re;
  try {
    re = new RegExp(str(p), flags + (flags.includes('d') ? '' : 'd') + (flags.includes('g') || flags.includes('y') ? '' : 'g'));
  } catch (e) { out.push('E'); continue; }
  const subj = str(s);
  re.lastIndex = Number(start);
  let m;
  try { m = re.exec(subj); } catch (e) { out.push('X'); continue; }
  if (m === null) { out.push('N'); continue; }
  out.push('M\t' + m.indices.map(g => g === undefined ? '-' : g[0] + ',' + g[1]).join(';'));
}
fs.writeFileSync(process.argv[3], out.join('\n') + '\n');
