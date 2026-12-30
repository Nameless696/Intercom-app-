const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const kotlin = fs.readFileSync('native/android/app/src/main/java/app/ridevoice/VoiceCodec.kt', 'utf8');
const swift = fs.readFileSync('native/ios/RideVoice/VoiceCodec.swift', 'utf8');

test('native codec declarations agree on frame dimensions', () => {
  assert.match(kotlin, /SAMPLES = 160/);
  assert.match(swift, /samples = 160/);
  assert.match(kotlin, /PACKET = 86/);
  assert.match(swift, /packetSize = 86/);
  assert.equal(6 + Math.ceil((160 - 1) / 2), 86);
});
test('native codecs use identical ADPCM tables', () => {
  const numbers = (source, pattern) => {
    const match = source.match(pattern);
    assert.ok(match, 'table declaration missing');
    return match[1].split(',').map(Number);
  };
  for (const name of ['steps', 'adjust']) {
    assert.deepEqual(
      numbers(kotlin, new RegExp(name + ' = intArrayOf\\(([0-9, -]+)\\)')),
      numbers(swift, new RegExp(name + ' = \\[([0-9, -]+)\\]'))
    );
  }
});
