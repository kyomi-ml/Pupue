// SPDX-License-Identifier: GPL-3.0-only
// Background optics adapted from kyomi-ml/Luma 3.4.0, src/fabric-renderer.js.
// One pass bends the field along the navigation and capture frame.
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
uniform vec4 tools, stage;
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
  vec4 side = lens(pixel,tools,min(tools.w,30.));
  vec3 bend = side.xyz + lens(pixel,stage,18.).xyz;
  float pane = side.w;
  uv -= bend.xy/viewport;
  vec2 aspect = vec2(resolution.x / resolution.y, 1.0);
  vec2 p = (uv - .5) * aspect;
  vec2 delta = (uv - cursor) * aspect;
  float proximity = presence * exp(-4.5 * dot(delta, delta));
  // Keep the silver folds from sweeping across the navigation on a fast pointer
  // move. Fade the dampening outside the pane so the blur samples a smooth field.
  if (tools.z > 0.) {
    vec2 gap = abs(pixel - tools.xy) - tools.zw;
    proximity *= mix(.18, 1., smoothstep(0., 80., max(gap.x, gap.y)));
  }
  p -= proximity * (.19 * delta + vec2(.09, -.058));

  // Use the measured tools and stage bounds in the same pass as the light field.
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
  let uniforms,layout;
  return {
    ready(){
      if(uniforms)return true;
      if(parallel && !gl.getProgramParameter(base,parallel.COMPLETION_STATUS_KHR))return false;
      if(!gl.getProgramParameter(base,gl.LINK_STATUS))throw Error("Link");
      const find=(p,names)=>Object.fromEntries(names.split(" ").map(key=>[key,gl.getUniformLocation(p,key)]));
      uniforms={...find(base,"resolution cursor time viewport tools stage presence haze")};
      return true;
    },
    resize(next){
      const {w,h,width,height,tools,stage}=layout=next;
      if(canvas.width!==w)canvas.width=w;
      if(canvas.height!==h)canvas.height=h;
      const u=uniforms;gl.useProgram(base);gl.uniform2f(u.resolution,w,h);
      gl.uniform2f(u.viewport,width,height);gl.uniform4fv(u.tools,tools);gl.uniform4fv(u.stage,stage);gl.uniform1f(u.haze,32);
    },
    draw(x,y,time){
      const u=uniforms,{w,h}=layout;
      gl.viewport(0,0,w,h);gl.useProgram(base);
      gl.uniform2f(u.cursor,x,y);gl.uniform1f(u.time,time);gl.uniform1f(u.presence,.75);
      gl.drawArrays(gl.TRIANGLES,0,3);
    },
    dispose(){gl.deleteProgram(base);}
  };
}
