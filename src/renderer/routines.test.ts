import assert from 'node:assert/strict';
import test from 'node:test';
import { summary, type Rule } from './routines';

const routine = { name: 'Report', steps: ['Open "Notes"', 'Press cmd+s'] };
const rule = (on: boolean, id = 'a'): Rule => ({ id, when: 'click "Save" in Notes', do: 'Report', on });

test('a routine says what starts it, or how long it is', () => {
  assert.equal(summary(routine, []), '2 steps');
  assert.equal(summary(routine, [rule(true)]), 'When you click "Save" in Notes');
  assert.equal(summary(routine, [rule(true), rule(true, 'b')]), 'Starts by itself in 2 cases');
  assert.equal(summary(routine, [rule(false)]), '2 steps · does not start by itself now');
  assert.equal(summary(routine, [{ ...rule(true), do: 'Another' }]), '2 steps');
});
