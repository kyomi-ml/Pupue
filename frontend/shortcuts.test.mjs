import test from "node:test";
import assert from "node:assert/strict";
import { defaults, learn, label, problem } from "./shortcuts.mjs";
test("named shortcuts only accept explicit supported keys",()=>{
  assert.equal(learn({code:"F12"}),null);
  assert.equal(learn({code:"KeyA",metaKey:true}),null);
  assert.equal(learn({code:"KeyA",repeat:true}),null);
  assert.equal(label(learn({code:"KeyM",altKey:true,ctrlKey:true})),"Ctrl + Alt + M");
  assert.equal(label(learn({button:4})),"XButton 2");
  assert.equal(label(learn({code:"Numpad9"})),"Num 9");
  assert.equal(label(learn({code:"Digit0",ctrlKey:true})),"Ctrl + 0");
  assert.equal(problem({...defaults()[0],key:6},[],"xbutton2"),"gateKey");
});
test("a press and a hold can share one binding, two holds cannot",()=>{
  const keys=defaults();
  assert.ok(keys.every(b=>!problem(b,keys)));
  const tap=keys[0];
  const hold={...tap,gesture:"hold",hold_ms:600,seconds:90};
  assert.equal(problem(hold,[tap,hold]),null);
  assert.equal(problem(hold,[tap,hold],null,89),"shortBuffer");
  assert.equal(problem(hold,[tap,hold],null,90),null);
  assert.equal(problem(hold,[tap,hold,{...hold}]),"conflict");
  assert.equal(problem({...hold,hold_ms:99},[]),"invalid");
  assert.equal(problem({...hold,seconds:1201},[]),"invalid");
  assert.equal(problem({...hold,key:65,modifiers:4},[]),"invalid");
  assert.equal(problem({...hold,key:115,modifiers:1},[]),"invalid");
});
