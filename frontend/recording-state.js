import { useSyncExternalStore } from "react";
import { call } from "./bridge";
let snapshot, revision = 0;
const listeners = new Set();
const subscribe = cb => { listeners.add(cb); return () => listeners.delete(cb); };
const current = () => snapshot;
const accept = value => {
  if (!value || !Number.isSafeInteger(value.revision) || value.revision <= revision) return;
  revision = value.revision;
  snapshot = value;
  for (const cb of listeners) cb();
};
window.addEventListener("silune-recording", e => accept(e.detail));
export const recordingBusy = () => !!(snapshot?.active || snapshot?.lab || snapshot?.photo);
export const action = async (op, args = {}) => {
  const value = await call("recording", { request: { op, ...args } });
  accept(value);
  return value;
};

export function useRecording(){
  return useSyncExternalStore(subscribe, current);
}

let checking=null;
export function inspect(lang){
  const ru=lang==="ru";
  if(checking?.ru===ru)return checking.request;
  const request=action("inspect",{ru}).finally(()=>{if(checking?.request===request)checking=null;});
  checking={ru,request};
  return request;
}
