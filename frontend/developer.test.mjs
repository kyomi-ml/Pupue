import test from "node:test";
import assert from "node:assert/strict";
import { settingsGesture } from "./developer.mjs";

test("the tenth consecutive activation opens developer settings exactly once",()=>{
  const clicks=settingsGesture();
  for(let i=0;i<19;++i)assert.equal(clicks.press(120*i),i===9);
  clicks.reset();
  assert.equal(clicks.press(2300),false);
});
test("a long pause, another action, slow repetition or a backwards clock cancels the gesture",()=>{
  for(const stop of ["reset","pause","backwards","slow"]){
    const taps=settingsGesture();
    const step=stop==="slow"?500:125;
    for(let i=0;i<9;++i)assert(!taps.press(step*i));
    if(stop==="reset")taps.reset();
    assert(!taps.press(stop==="pause"?step*8+651:stop==="backwards"?0:step*9),stop);
  }
});
