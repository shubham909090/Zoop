import {test} from 'node:test';
import assert from 'node:assert/strict';
import {compactResult} from './compact';
import {parseCliArgs} from './cli';

test('snapshot controls print as one short line each, everywhere they appear', () => {
  const c = {ref:'@s1:e5',role:'textfield',name:'Address',description:'Address',value:'trello.com',states:['collapsed','focused'],actions:['Click','SetValue'],depth:8,cell:'B2'};
  const out = compactResult({ok:true,controls:[c],snapshot:{controls:[{role:'statictext',name:'Done',value:'Done',depth:3}]},results:[{controls:[]}]}) as any;
  assert.deepEqual(out.controls,['@s1:e5 textfield "Address" = "trello.com" focused cell="B2"']);
  assert.deepEqual(out.snapshot.controls,['statictext "Done"']);
  const combo = compactResult({controls:[{ref:'@s1:e6',role:'combobox',name:'Size',description:'Pick',states:['collapsed'],actions:['Expand']}]}) as any;
  assert.deepEqual(combo.controls,['@s1:e6 combobox "Size" desc "Pick" collapsed']);
});

test('wait-for and limit parse into one snapshot request', () => {
  assert.deepEqual(parseCliArgs(['wait-for','w-3','Success','200']),{kind:'engine',request:{op:'snapshot',windowId:'w-3',query:'Success',waitSeconds:200}});
  assert.throws(() => parseCliArgs(['wait-for','w-3','Success','900']));
  assert.deepEqual(parseCliArgs(['snapshot','w-3','--limit','40']),{kind:'engine',request:{op:'snapshot',windowId:'w-3',limit:'40'}});
});

test('a field always shows its text; test-browser controls stay objects', () => {
  const out = compactResult({controls:[{ref:'@s1:e1',role:'textfield',name:'Paris',value:'Paris'}]}) as any;
  assert.deepEqual(out.controls,['@s1:e1 textfield "Paris" = "Paris"']);
  const web = {controls:[{role:'button',name:'Go',element:'b1'}]};
  assert.deepEqual(compactResult(web), web);
});

test('long texts are cut only in big reads', () => {
  const long = 'x'.repeat(200);
  const one = (n: number) => compactResult({ controls: Array.from({ length: n }, () => ({ role: 'text', name: long })) }) as any;
  assert.equal(one(3).controls[0], JSON.stringify(long).replace(/^/, 'text '));
  assert.equal(one(30).controls[0], `text ${JSON.stringify('x'.repeat(160) + '…(+40)')}`);
  // A search shows whole texts: its match may sit late in them.
  const search = compactResult({ totalControls: 90, controls: Array.from({ length: 30 }, () => ({ role: 'text', name: long })) }) as any;
  assert.equal(search.controls[0], `text ${JSON.stringify(long)}`);
});
