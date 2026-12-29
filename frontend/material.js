// SPDX-License-Identifier: GPL-3.0-only
// Shader sources from kyomi-ml/Luma 3.4.0, src/fabric-renderer.js and src/ribbon.js
// (89466e0d2330355bc77883da9105a1f0192954bf). Silune binds both to one GPU
// surface and clips the ribbon to the scrolling recording banner.
const sceneVertex = `#version 300 es
void main() {
  vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const sceneFragment = `#version 300 es
precision highp float;
uniform vec2 resolution;
uniform vec2 cursor;
uniform vec2 viewport;
uniform vec4 rail, dock;
uniform float haze;

// The signed distance in CSS pixels drives both refraction and frosting.
// The two masks must follow the same corners through zoom and resize.
vec4 lens(vec2 pixel, vec4 box, float radius) {
  if (box.z <= 0. || box.w <= 0.) return vec4(0.);
  vec2 p = pixel - box.xy;
  vec2 q = abs(p) - box.zw + radius;
  vec2 corner = max(q,0.);
  float d = length(corner) + min(max(q.x,q.y),0.) - radius;
  float inside = 1. - smoothstep(-1.6,1.6,d);
  if (d>=0. || d< -24.) return vec4(0.,0.,0.,inside);
  vec2 normal = sign(p) * (length(corner) > .001 ? normalize(corner) :
    (q.x>q.y ? vec2(1.,0.) : vec2(0.,1.)));
  float edge = smoothstep(-24.,0.,d);
  float reflection = pow(abs(dot(normal,normalize(vec2(-.52,.88)))),4.);
  float glint = (.16+.58*reflection)*smoothstep(-5.,0.,d)
               + .10 * edge * reflection;
  return vec4(vec3(normal*edge*36.,glint) * smoothstep(0.,3.4,-d),inside);
}
// Broaden each light band by its blur radius and conserve its integrated
// brightness. This avoids an offscreen blur pass and any frame history.
float band(float distanceToFold, float width, float spread) {
  float soft = sqrt(width*width + spread*spread);
  return (width / soft) * (1. - smoothstep(0., soft, distanceToFold));
}
uniform float time;
uniform float presence;
out vec4 color;

void main() {
  vec2 uv = gl_FragCoord.xy / resolution;
  vec2 pixel = uv*viewport;
  vec4 side = lens(pixel,rail,22.);
  vec3 bend = side.xyz + lens(pixel,dock,20.).xyz;
  float pane = side.w;
  uv -= bend.xy/viewport;
  vec2 aspect = vec2(resolution.x / resolution.y, 1.0);
  vec2 p = (uv - .5) * aspect;
  vec2 delta = (uv - cursor) * aspect;
  float proximity = presence * exp(-4.5 * dot(delta, delta));
  // Keep the silver folds from sweeping across the profile on a fast pointer
  // move. Fade the dampening outside the pane so the blur samples a smooth field.
  if (rail.z > 0.) {
    vec2 gap = abs(pixel - rail.xy) - rail.zw;
    proximity *= mix(.18, 1., smoothstep(0., 80., max(gap.x, gap.y)));
  }
  p -= proximity * (.19 * delta + vec2(.09, -.058));

  // Use the measured rail and dock bounds in the same pass as the light field.
  // Two soft pools of light. Compact falloffs leave the unlit fabric truly black.
  float t = time * .24;
  vec2 q = p / vec2(aspect.x, 1.);
  q.x += .065 * sin(4.2*q.y + t) + .036 * cos(5.*q.x - .73*t);
  q.y += .10 * sin(q.x * 5.2 + .76*t) - .055 * cos(q.y*4. - t);
  float sweep = q.y - .54*q.x + .14*sin(4.6*q.x - .53*t);
  vec2 left = vec2((q.x + .34 - .11*sin(.91*t)) * 1.62, (sweep - .29) * 3.32);
  vec2 right = vec2((q.x - .4 + .12*cos(.63*t)) * 1.86, (sweep + .32) * 2.92);
  float key = 1. - smoothstep(.0, 1., length(left));
  float fill = 1. - smoothstep(.0, 1., length(right));
  float silver = .57*key*key + .48*fill*fill + .14*(key + fill);
  silver += .16 * proximity * (key + fill);
  // Give the broad lenses something to refract between the two light pools.
  // Both folds follow the same warped coordinates as the fabric.
  float fold = sweep + .086 * cos(5. * q.x + .46 * t);
  float crest = abs(fold - .107);
  float echo = abs(fold + .175);
  // Widths above are in normalized screen coordinates. A smoothstep band
  // has variance 2/15 of its squared half-width.
  float spread = pane * 2.74 * haze / viewport.y;
  silver += .17 * band(crest,.068,spread)
          + .13 * band(crest,.016,spread)
          + .15 * band(echo,.05,spread);
  silver += bend.z * mix(1.,.16,pane);
  silver *= mix(1.,.52,pane);
  // Dither only lit pixels to soften 8-bit gradient steps.
  float noise = fract(52.982 * fract(dot(gl_FragCoord.xy, vec2(.06711, .005837)))) - .5;
  color = vec4(vec3(.69*silver + .012 + noise/255. * smoothstep(0., .012, silver)), 1.);
}`;
// One triangle strip. Degenerate triangles separate the strands without a draw call per strand.
const vertex = `#version 300 es
uniform float phase, bass, thickness;
out vec4 dye;
out float distanceToLine;
void main(){
  int n=gl_VertexID%262;
  int i=clamp(n-2,0,257);
  float s=float(gl_VertexID/262)/111.;
  float u=float(i/2)/128.;
  float edge=float(i%2)-.5;
  float x=u+.045*cos(s*4.+u*7.+phase)*sin(u*3.141593);
  float env=pow(sin(u*2.89),1.25);
  float line=.285*sin(10.3*u-3.1*s+phase+.3)+.135*cos(16.*u+1.6*s+phase)+.29*(s-.5);
  float offset=env*line*(.92+.19*bass)+.072*sin(7.*u+4.*s);
  float y=.50+offset/(1.+.82*offset*offset);
  float glint=pow(.5+.5*cos(u*30.-2.8*s-.48*phase+2.),3.);
  float light=.49+.47*glint+.12*sin(17.*u+phase);
  float alpha=(.27+.54*pow(abs(sin(9.3*s+.6)),4.))*smoothstep(.0,.24,u);
  dye=vec4(vec3(light)*alpha,alpha);
  // Expand only this strip for analytic coverage. No MSAA attachments for
  // the full-window shader. One distance unit is a single strand width.
  distanceToLine=edge*4.;
  gl_Position=vec4(2.*x-1.,1.-2.*y+distanceToLine*thickness,0.,1.);
}`
const fragment = `#version 300 es
precision mediump float;
in vec4 dye;
in float distanceToLine;
out vec4 color;
void main(){
  float reach=max(.001,length(vec2(dFdx(distanceToLine),dFdy(distanceToLine))));
  float coverage=clamp(.5+(.5-abs(distanceToLine))/reach,0.,min(1.,1./reach));
  color=dye*coverage;
}`

function program(gl,v,f){
  const p=gl.createProgram();
  if(!p)throw Error("Program");
  try{
    for(const [type,source] of [[gl.VERTEX_SHADER,v],[gl.FRAGMENT_SHADER,f]]){
      const shader=gl.createShader(type);
      if(!shader)throw Error("Shader");
      gl.shaderSource(shader,source);gl.compileShader(shader);
      gl.attachShader(p,shader);gl.deleteShader(shader);
    }
    gl.linkProgram(p);
    return p;
  }catch(e){gl.deleteProgram(p);throw e;}
}
export function renderer(canvas){
  const gl=canvas.getContext("webgl2",{alpha:false,antialias:false,depth:false,stencil:false,
    preserveDrawingBuffer:false,powerPreference:"low-power",failIfMajorPerformanceCaveat:true});
  if(!gl)return;
  const parallel=gl.getExtension("KHR_parallel_shader_compile");
  const base=program(gl,sceneVertex,sceneFragment);
  let silk;
  try{silk=program(gl,vertex,fragment);}catch(e){gl.deleteProgram(base);throw e;}
  let uniforms,layout;
  return {
    ready(){
      if(uniforms)return true;
      if(parallel && [base,silk].some(p=>!gl.getProgramParameter(p,parallel.COMPLETION_STATUS_KHR)))return false;
      if([base,silk].some(p=>!gl.getProgramParameter(p,gl.LINK_STATUS)))throw Error("Link");
      const find=(p,names)=>Object.fromEntries(names.split(" ").map(key=>[key,gl.getUniformLocation(p,key)]));
      uniforms={...find(base,"resolution cursor time viewport rail dock presence haze"),...find(silk,"phase bass thickness")};
      return true;
    },
    resize(next){
      const {w,h,width,height,rail,dock}=layout=next;
      if(canvas.width!==w)canvas.width=w;
      if(canvas.height!==h)canvas.height=h;
      const u=uniforms;gl.useProgram(base);gl.uniform2f(u.resolution,w,h);
      gl.uniform2f(u.viewport,width,height);gl.uniform4fv(u.rail,rail);gl.uniform4fv(u.dock,dock);gl.uniform1f(u.haze,32);
    },
    draw(x,y,time,phase){
      const u=uniforms,{w,h,banner}=layout;
      gl.viewport(0,0,w,h);gl.useProgram(base);
      gl.uniform2f(u.cursor,x,y);gl.uniform1f(u.time,time);gl.uniform1f(u.presence,.75);
      gl.drawArrays(gl.TRIANGLES,0,3);
      if(!banner)return;
      gl.enable(gl.SCISSOR_TEST);gl.scissor(...banner.clip);
      gl.viewport(...banner.view);gl.useProgram(silk);
      gl.enable(gl.BLEND);gl.blendFunc(gl.ONE,gl.ONE_MINUS_SRC_ALPHA);
      gl.uniform1f(u.thickness,Math.max(2.4/banner.view[3],.006));
      gl.uniform1f(u.phase,phase);gl.uniform1f(u.bass,0);
      gl.drawArrays(gl.TRIANGLE_STRIP,0,112*262);
      gl.disable(gl.BLEND);gl.disable(gl.SCISSOR_TEST);
    },
    dispose(){gl.deleteProgram(base);gl.deleteProgram(silk);}
  };
}
