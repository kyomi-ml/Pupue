// A convenience for infrequently used settings. This is not authorization.
// Count activations, never pointerdown plus click. A different target, a
// backgrounded page or a long gap cancels the gesture.
export function settingsGesture(){
  let count=0,last=0,first=0;
  const reset=()=>{count=0;last=0;first=0;};
  return {
    reset,
    press(now){
      if(!Number.isFinite(now)){reset();return false;}
      if(count&&(now<last||now-last>650||now-first>4200))reset();
      if(!count)first=now;
      last=now;
      if(++count<10)return false;
      reset();return true;
    }
  };
}
