import {test} from "node:test";
import assert from "node:assert/strict";
import {language,tr,localFields} from "./locale.mjs";
test("Russian remains default on upgrade, system language on request",()=>{
  assert.equal(language(undefined,"en-US"),"ru");
  assert.equal(language("auto","ru-RU"),"ru");
  assert.equal(language("auto","de-DE"),"en");
  assert.equal(tr("Проверить подключение"),"Check connection");
  assert.equal(tr(" Допустимо от ")," Allowed from ");
  assert.equal(tr("constructor"),"constructor");
  assert.equal(language("ru"),"ru");
  assert.equal(tr("Настройки"),"Настройки");
});
test("localization leaves schema names, values and labels intact",()=>{
 const field={key:"monitor",label:"Монитор",hint:"hint",choices:[0,1]};
 const translated=localFields([field],language("en"));
 assert.equal(translated.monitor.label,"Monitor");
 assert.equal(field.label,"Монитор");
 assert.deepEqual(translated.monitor.choices,[0,1]);
});
