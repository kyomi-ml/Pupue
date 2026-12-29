const series = (count,first,label) => Array.from({length:count},(_,i)=>[first+i,label(i)]);
export const keys = [
  ...series(24,112,i=>"F"+(i+1)).filter(([key])=>key!==123),
  [5,"XButton 1"], [6,"XButton 2"],
  ...series(26,65,i=>String.fromCharCode(i+65)),...series(10,48,String),...series(10,96,i=>"Num "+i),
];
export const modifiers = [[2,"Ctrl"],[1,"Alt"],[4,"Shift"]];
export const label = b => [
  ...modifiers.filter(([flag])=>b.modifiers&flag).map(([,s])=>s),
  keys.find(([k])=>k===b.key)?.[1],
].join(" + ");

export const defaults = (modifiers=3) => ["clip","clip","mark","record","pause","snapshot"]
  .map((command,i)=>({command,key:i+116,modifiers,gesture:"press",hold_ms:0,seconds:i?null:15}));

export function learn(e){
  if(e.metaKey || e.repeat) return null;
  const code=e.code || "";
  const number=Number(code.replace(/^(F|Numpad|Digit)/,""));
  let key;
  if(e.button===3 || e.button===4)key=e.button+2;
  else if(/^F\d+$/.test(code))key=111+number;
  else if(/^Key[A-Z]$/.test(code))key=code.charCodeAt(3);
  else if(/^Digit\d$/.test(code))key=48+number;
  else if(/^Numpad\d$/.test(code))key=96+number;
  if(!keys.some(([k])=>k===key))return null;
  return {key,modifiers:Number(!!e.altKey)+Number(!!e.ctrlKey)*2+Number(!!e.shiftKey)*4};
}
export function problem(b,bindings,gate,limit){
  if(b.key===5 || b.key===6){
    if(gate==="xbutton"+(b.key-4))return "gateKey";
  }
  if((b.key>=48 && b.key<112 && !(b.modifiers&3)) || (b.key===115 && b.modifiers&1))return "invalid";
  if(b.gesture!=="press" && (!Number.isInteger(b.hold_ms) || b.hold_ms<(b.gesture==="hold"?100:0) || b.hold_ms>5000))return "invalid";
  if(b.command==="clip" && b.seconds!=null && (!Number.isInteger(b.seconds) || b.seconds<15 || b.seconds>1200))return "invalid";
  if(b.command==="clip" && limit && b.seconds>limit)return "shortBuffer";
  const pair=bindings.find(other=>other!==b && b.key===other.key && b.modifiers===other.modifiers &&
    ((b.gesture==="press")===(other.gesture==="press") || b.gesture==="while_held" && !b.hold_ms || other.gesture==="while_held" && !other.hold_ms));
  return pair?"conflict":null;
}
