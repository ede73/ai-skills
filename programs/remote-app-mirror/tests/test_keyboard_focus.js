const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const test = require('node:test');

const source = fs.readFileSync(path.join(__dirname, '../web/mirror.js'), 'utf8');
const helper = source.match(/function shouldFocusTextCapture\(pointerType\)\{[^}]+\}/)?.[0];
assert.ok(helper, 'keyboard focus policy should exist in mirror.js');

function shouldFocus(pointerType, isTouchDevice) {
  const context = { touchInputDevice: isTouchDevice };
  return vm.runInNewContext(`${helper}; shouldFocusTextCapture(${JSON.stringify(pointerType)})`, context);
}

test('touch taps do not focus the hidden text input and summon the mobile keyboard', () => {
  assert.equal(shouldFocus('touch', true), false);
  assert.equal(shouldFocus('mouse', true), false);
  assert.equal(shouldFocus('touch', false), false);
});

test('desktop mouse clicks keep physical keyboard capture', () => {
  assert.equal(shouldFocus('mouse', false), true);
});
