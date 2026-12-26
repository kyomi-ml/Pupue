import { monitor } from "./zowie.js";
// Procedural illustrations. No downloaded meshes, vendor CAD or device fingerprints.
import * as T from "three";
import { lion } from "./ulx.mjs";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";

const TAU = Math.PI * 2;
const steel = 0x9297a1;
const body = 0x32353a;
const charcoal = 0x15161a;
const dark = 0x08090a;
const white = 0xe6e8ec;
function metal(color, roughness = 0.43, metalness = 0.32) {
  return new T.MeshStandardMaterial({
    color,
    roughness,
    metalness,
    side: T.DoubleSide,
  });
}
function part(parent, shape, mat, x = 0, y = 0, z = 0) {
  const mesh = new T.Mesh(shape, mat);
  mesh.position.set(x, y, z);
  parent.add(mesh);
  return mesh;
}
function block(parent, mat, dim, pos, r = 0.04) {
  return part(parent, new RoundedBoxGeometry(...dim, 3, r), mat, ...pos);
}
function cylinder(parent, mat, radius, length, pos) {
  const p = part(
    parent,
    new T.CylinderGeometry(radius, radius, length, 48),
    mat,
    ...pos,
  );
  p.rotation.x = Math.PI / 2;
  return p;
}
// An arch over a rounded footprint. The shoulder position and waist vary by silhouette.
function point(u, v, shape) {
  const a = Math.sin((u * Math.PI) / 2),
    b = Math.sin((v * Math.PI) / 2);
  const x = 2.12 * a;
  const [shoulder, waist, spread, peak] = shape;
  const width =
    spread *
    (1 - waist * Math.exp(-((a * 3) ** 2)) + 0.055 * a) *
    Math.pow(Math.max(0.00001, 1 - a ** 6), 0.33);
  const height =
    0.54 + peak * Math.exp(-(((a - shoulder) * 1.46) ** 2)) - 0.065 * a;
  const cap =
    Math.pow(Math.max(0, 1 - a ** 12), 0.52) *
    Math.pow(Math.max(0, 1 - b ** 4), 0.46);
  return [x, 0.14 + cap * height, width * b];
}
function panel(group, mat, shape, from, to, left, right, n, m, holes = false) {
  const coords = [],
    faces = [];
  const vertex = (x, y, depth = 0) => {
    const v = point(
      from + (x * (to - from)) / n,
      left + (y * (right - left)) / m,
      shape,
    );
    coords.push(
      v[0] * (1 - depth * 0.24),
      v[1] - depth,
      v[2] * (1 - depth * 0.76),
    );
    return coords.length / 3 - 1;
  };
  const corners = [
    [-0.5, -0.5],
    [0, -0.5],
    [0.5, -0.5],
    [0.5, 0],
    [0.5, 0.5],
    [0, 0.5],
    [-0.5, 0.5],
    [-0.5, 0],
  ];
  const octagon = [
    [-0.234, -0.336],
    [0, -0.36],
    [0.234, -0.336],
    [0.385, 0],
    [0.234, 0.336],
    [0, 0.36],
    [-0.234, 0.336],
    [-0.385, 0],
  ];
  const quad = (a, b, c, d) => faces.push(a, c, b, a, d, c);
  for (let i = 0; i < n; i++)
    for (let j = 0; j < m; j++) {
      const ring = (ps, scale = 1, depth = 0) =>
        ps.map(([x, y]) =>
          vertex(i + 0.5 + x * scale, j + 0.5 + y * scale, depth),
        );
      const a = ring(corners);
      if (!holes || i < 1 || i >= n - 2 || j < 1 || j >= m - 1) {
        const o = vertex(i + 0.5, j + 0.5);
        for (let k = 0; k < 8; k++) faces.push(o, a[(k + 1) % 8], a[k]);
      } else {
        const b = ring(octagon),
          c = ring(octagon, 0.91, 0.016),
          d = ring(octagon, 0.88, 0.093);
        for (let k = 0; k < 8; k++) {
          const l = (k + 1) % 8;
          quad(a[k], a[l], b[l], b[k]);
          quad(b[k], b[l], c[l], c[k]);
          quad(c[k], c[l], d[l], d[k]);
        }
      }
    }
  const geo = new T.BufferGeometry();
  geo.setAttribute("position", new T.Float32BufferAttribute(coords, 3));
  geo.setIndex(faces);
  geo.computeVertexNormals();
  // Shared perimeter normals smooth the sculpted shell while preserving hole bevels.
  const normals = geo.getAttribute("normal"),
    map = new Map();
  for (let i = 0; i < normals.count; i++) {
    const key = coords
      .slice(i * 3, i * 3 + 3)
      .map((x) => Math.round(x * 1e4))
      .join(",");
    if (!map.has(key)) map.set(key, { vector: new T.Vector3(), ids: [] });
    const p = map.get(key);
    p.vector.add(new T.Vector3().fromBufferAttribute(normals, i));
    p.ids.push(i);
  }
  for (const p of map.values()) {
    const v = p.vector.normalize();
    for (const i of p.ids) normals.setXYZ(i, v.x, v.y, v.z);
  }
  return part(group, geo, mat);
}
const profiles = {
  ulx: [0.27, 0.09, 1, 0.7],
  superlight: [0.18, 0.05, 1, 0.79],
  viper: [0.23, 0.12, 1.04, 0.71],
  zowie: [0.31, 0.1, 0.97, 0.8],
  pulsar: [0.39, 0.06, 1, 0.74],
  lamzu: [0.34, 0.14, 1.05, 0.76],
  rival: [0.28, 0.13, 1.08, 0.72],
  generic: [0.2, 0.03, 0.96, 0.78],
};
function mouse(root, style) {
  const shape = profiles[style] ?? profiles.ulx;
  const holes = false;
  const paint = metal(
    style === "superlight" || style === "lamzu" ? 0xbfc2c7 : 0x44484e,
    0.37,
    0.45,
  );
  const trim = metal(body),
    shadow = metal(dark, 0.73, 0.01),
    accent = metal(steel, 0.28, 0.56);
  const base = panel(root, shadow, shape, -1, 1, -1, 1, 39, 26);
  base.scale.set(0.984, 0.89, 0.967);
  base.position.y = -0.018;
  block(root, shadow, [3.45, 0.175, 1.63], [0, 0.105, 0], 0.08);
  panel(root, paint, shape, -0.024, 1, -1, 1, 14, 16, holes);
  const buttons = [];
  for (const sign of [1, -1]) {
    const range = sign === 1 ? [0.082, 1] : [-1, -0.082];
    const button = panel(root, paint, shape, -0.998, -0.034, ...range, 17, 12);
    buttons.push(button);
    const buttonSide = block(
      root,
      trim,
      [0.63, 0.153, 0.106],
      [sign === 1 ? -0.77 : -0.063, 0.647, 0.939],
      0.052,
    );
    buttonSide.rotation.y = sign === 1 ? 0.06 : 0.04;
    buttons.push(buttonSide);
  }
  const wheel = new T.Group();
  wheel.position.set(-1.064, 0.855, 0);
  root.add(wheel);
  cylinder(wheel, accent, 0.245, 0.263, [0, 0, 0]);
  cylinder(wheel, shadow, 0.235, 0.278, [0, 0, 0]);
  cylinder(wheel, trim, 0.266, 0.21, [0, 0, 0]);
  const tread = new RoundedBoxGeometry(0.027, 0.017, 0.19, 1, 0.007);
  for (let i = 0; i < 38; i++) {
    const a = (TAU * i) / 38;
    part(
      wheel,
      tread,
      shadow,
      0.264 * Math.cos(a),
      0.264 * Math.sin(a),
      0,
    ).rotation.z = a;
  }
  for (const sign of [-1, 1]) {
    const rail = block(
      root,
      accent,
      [1.11, 0.018, 0.025],
      [-1.36, 0.637, sign * 0.138],
      0.008,
    );
    rail.rotation.z = 0.216;
  }
  return {
    buttons: [buttons[0], wheel, buttons[2], buttons[1], buttons[3]],
    wheel,
  };
}
export function attachScene(canvas, kind, style, reduced) {
  const renderer = new T.WebGLRenderer({
    canvas,
    alpha: true,
    antialias: true,
    powerPreference: "low-power",
  });
  renderer.setPixelRatio(Math.min(2.4, Math.max(1.25, devicePixelRatio)));
  renderer.toneMapping = T.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.06;
  const scene = new T.Scene(),
    perspective = new T.PerspectiveCamera(19, 1, 0.1, 80);
  const parallel = new T.OrthographicCamera(-4, 4, 2, -2, 0.1, 80);
  let camera = perspective;
  camera.position.set(0, 0, 8.2);
  const pivot = new T.Group(),
    root = new T.Group();
  scene.add(pivot);
  pivot.add(root);
  const display = kind === "monitor";
  root.position.y = display ? -0.12 : -0.68;
  const exact = !display && style === "ulx";
  const { buttons, wheel } = display
    ? monitor(root)
    : exact
      ? lion(root)
      : mouse(root, style);
  if (display) {
    const bounds = new T.Box3().setFromObject(root, true);
    const mid = bounds.getCenter(new T.Vector3()).sub(root.position);
    root.scale.setScalar(3.55 / bounds.getSize(new T.Vector3()).y);
    root.position.copy(mid.multiplyScalar(-root.scale.x));
  }
  if (exact) {
    root.scale.setScalar(4.5 / 121.3);
    root.position.set(-2.25, -0.635, 0);
  }
  scene.add(new T.HemisphereLight(0xf3f5ff, 0x393a41, 1.9));
  for (const [x, y, z, power, color] of [
    [-5, 6, 2, 4.7, 0xffffff],
    [2, 1.9, -4, 8.5, 0xe3e8f4],
    [5, -1, 3, 1.5, 0xe6e7ee],
  ]) {
    const l = new T.DirectionalLight(color, power);
    l.position.set(x, y, z);
    scene.add(l);
  }
  const initial = display ? [0.48, 0.19] : [-0.7, 0.73];
  const [a, b] = initial;
  let tx = a,
    ty = b,
    angle = a,
    elev = b,
    spin = 0,
    id = 0,
    stopped = false,
    held = 0;
  const rest = buttons.map((p) => p.position.y);
  // Keep the entire swept silhouette inside the view as the viewer turns it over.
  const samples = [];
  if (!display) {
    root.updateMatrixWorld(true);
    root.traverse((p) => {
      const attr = p.geometry?.attributes.position;
      if (!attr) return;
      const step = Math.max(1, Math.floor(attr.count / 110));
      for (let i = 0; i < attr.count; i += step)
        samples.push(
          new T.Vector3()
            .fromBufferAttribute(attr, i)
            .applyMatrix4(p.matrixWorld),
        );
    });
  }
  function fit() {
    if (!samples.length) return;
    const p = new T.Vector3();
    let top = -10,
      bottom = 10;
    for (const v of samples) {
      p.copy(v).applyQuaternion(pivot.quaternion);
      const y =
        camera === parallel
          ? p.y
          : (p.y * camera.position.z) / (camera.position.z - p.z);
      top = Math.max(top, y);
      bottom = Math.min(bottom, y);
    }
    pivot.position.y = -(top + bottom) / 2 + 0.05;
    camera.zoom =
      camera === parallel ? 1 : Math.min(1.09, 3.66 / (top - bottom));
    camera.updateProjectionMatrix();
  }
  let last = 0;
  function draw(now) {
    id = 0;
    if (document.hidden || stopped) return;
    const dt = Math.max(0.001, Math.min(0.04, (now - last) / 1000 || 0.016));
    last = now;
    const k = reduced ? 1 : 1 - Math.exp(-dt * 17);
    angle += (tx - angle) * k;
    elev += (ty - elev) * k;
    pivot.rotation.set(elev, angle, 0, "XYZ");
    fit();
    buttons.forEach((p, i) => {
      const pressed = held & [1, 4, 2, 8, 16][i];
      p.position.y = rest[i] - (pressed ? (exact ? 0.58 : 0.047) : 0);
      if (!p.userData.base) p.userData.base = p.material?.color.clone();
      if (p.material) {
        if (!p.userData.own) {
          p.material = p.material.clone();
          p.userData.own = true;
        }
        p.material.color.copy(p.userData.base);
        if (pressed) p.material.color.setHex(white);
      }
    });
    if (wheel) wheel.rotation.z = spin;
    renderer.render(scene, camera);
    if (Math.abs(angle - tx) + Math.abs(elev - ty) > 0.0005) request();
  }
  function request() {
    if (!id && !stopped && !document.hidden) id = requestAnimationFrame(draw);
  }
  const observer = new ResizeObserver(() => {
    const w = Math.max(1, canvas.clientWidth),
      h = Math.max(1, canvas.clientHeight);
    renderer.setSize(w, h, false);
    perspective.aspect = w / h;
    const band =
      (display ? 2.76 : 2.08) * Math.max(1, 1.4 / perspective.aspect);
    parallel.top = band;
    parallel.bottom = -band;
    parallel.right = band * perspective.aspect;
    parallel.left = -parallel.right;
    parallel.position.z = 15;
    parallel.updateProjectionMatrix();
    perspective.position.z =
      (display ? 13.5 : 12.42) * Math.max(1, 1.44 / perspective.aspect);
    perspective.updateProjectionMatrix();
    request();
  });
  observer.observe(canvas);
  const hide = () => {
    held = 0;
    request();
  };
  document.addEventListener("visibilitychange", hide);
  return {
    rotate(x, y) {
      tx += x;
      ty = Math.max(-1.57, Math.min(1.57, ty + y));
      request();
    },
    wheel(y) {
      spin += Math.sign(y) * 0.48;
      request();
    },
    hold(mask) {
      held = mask;
      request();
    },
    project(yaw, pitch) {
      camera = parallel;
      tx = yaw;
      ty = pitch;
      request();
    },
    reset() {
      camera = perspective;
      tx = a;
      ty = b;
      held = 0;
      request();
    },
    dispose() {
      stopped = true;
      cancelAnimationFrame(id);
      observer.disconnect();
      document.removeEventListener("visibilitychange", hide);
      const resources = new Set();
      root.traverse((p) => {
        if (p.isMesh) {
          resources.add(p.geometry);
          resources.add(p.material);
          if (p.material.map) resources.add(p.material.map);
        }
      });
      resources.forEach((o) => o.dispose());
      renderer.dispose();
      renderer.forceContextLoss();
    },
  };
}
