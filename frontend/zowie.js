// XL2586X, millimetres. See docs/ZOWIE.md for the source of each dimension.
import * as T from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";
import { mergeGeometries } from "three/examples/jsm/utils/BufferGeometryUtils.js";

const pi = Math.PI;
const W = 576.15,
  H = 336,
  TOP = H / 2,
  DW = 535.68,
  DH = 298.08;
const FLOOR = TOP - 517.3;
const AXIS = -90,
  FRONT = 17.7;
const tilt = (-10 * pi) / 180;
const material = (color, roughness = 0.57, metalness = 0.11) =>
  new T.MeshStandardMaterial({
    color,
    roughness,
    metalness,
    side: T.DoubleSide,
  });
const matte = (color) =>
  new T.MeshPhongMaterial({
    color,
    specular: 0x141414,
    shininess: 16,
    side: T.DoubleSide,
  });

function mesh(group, geo, mat, x, y, z) {
  const obj = new T.Mesh(geo, mat);
  obj.position.set(x, y, z);
  group.add(obj);
  return obj;
}

function box(group, mat, w, h, d, x, y, z, radius = 0) {
  const shape = radius
    ? new RoundedBoxGeometry(w, h, d, 2, radius)
    : new T.BoxGeometry(w, h, d);
  return mesh(group, shape, mat, x, y, z);
}

function disc(group, mat, radius, length, x, y, z) {
  return mesh(
    group,
    new T.CylinderGeometry(radius, radius, length, 48),
    mat,
    x,
    y,
    z,
  );
}

function mould(group, mat, outline, thickness, bevel, x, y, z) {
  return mesh(
    group,
    new T.ExtrudeGeometry(outline, {
      depth: thickness - bevel * 2,
      bevelSize: bevel,
      bevelThickness: bevel,
      bevelSegments: 3,
      curveSegments: 7,
    }),
    mat,
    x,
    y,
    z,
  );
}

function texture(width, height, paint) {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  paint(canvas.getContext("2d"));
  const tex = new T.CanvasTexture(canvas);
  tex.colorSpace = T.SRGBColorSpace;
  tex.anisotropy = 4;
  return tex;
}

// Original monochrome wallpaper. Soft overlapping metallic ribbons, with a
// fine horizon line where the illuminated edge turns away from the viewer.
function wallpaper(c) {
  const shade = c.createLinearGradient(0, 0, 1460, 866);
  shade.addColorStop(0, "#484b51");
  shade.addColorStop(0.34, "#1c1e22");
  shade.addColorStop(0.75, "#090a0d");
  shade.addColorStop(1, "#202225");
  c.fillStyle = shade;
  c.fillRect(0, 0, 1536, 864);
  const silk = (y, a, b, d, e, f, g, light, dark) => {
    const path = new Path2D();
    path.moveTo(-20, y);
    path.bezierCurveTo(a, b, d, e, f, g);
    path.lineTo(1600, 1120);
    path.lineTo(-20, 1120);
    const fill = c.createLinearGradient(210, 230, 920, 1010);
    for (const [stop, color] of [
      [0, dark],
      [0.26, "#353940"],
      [0.44, "#898d94"],
      [0.54, light],
      [0.63, "#686b70"],
      [0.86, dark],
      [1, "#0b0c0f"],
    ])
      fill.addColorStop(stop, color);
    c.fillStyle = fill;
    c.fill(path);
    c.strokeStyle = "#e3e7edb5";
    c.lineWidth = 1.65;
    c.stroke(path);
  };
  silk(430, 850, 1020, 950, -240, 1600, -70, "#d5d9de", "#17191e");
  silk(362, 840, 890, 990, -80, 1600, 60, "#fafbfe", "#121419");
  silk(490, 780, 852, 1000, 64, 1600, 285, "#828991", "#111216");
  silk(570, 760, 1170, 980, 188, 1600, 412, "#d5d8dc", "#0a0b0e");
  const vignette = c.createRadialGradient(744, 405, 190, 744, 405, 902);
  vignette.addColorStop(0, "#00000000");
  vignette.addColorStop(1, "#00000076");
  c.fillStyle = vignette;
  c.fillRect(0, 0, 1536, 864);
}

// A circular-ended slot, also used for the perforated grille and recessed I/O.
function slot(c, x, y, w, h, radius, color) {
  c.beginPath();
  c.roundRect(x, y, w, h, radius);
  c.fillStyle = color;
  c.fill();
}

function emblem(c, x, y, scale, color) {
  c.save();
  c.translate(x, y);
  c.scale(scale, scale);
  c.strokeStyle = color;
  c.lineCap = "round";
  c.lineWidth = 4;
  for (let i = 0; i < 2; i++) {
    c.beginPath();
    c.moveTo(-15, -16);
    c.lineTo(6, -16);
    c.bezierCurveTo(19, -16, 20, 3.6, 6, 3.6);
    c.lineTo(-5, 3.6);
    c.stroke();
    c.rotate(pi);
  }
  c.restore();
}

function rearDetail(c) {
  c.scale(3, 3);
  c.fillStyle = "#353535";
  c.fillRect(0, 0, 577, H);
  c.translate(W / 2, TOP);
  // Coordinates on the outside of the back cover, viewed from behind.
  slot(c, -102, -85, 204, 139, 69, "#141517");
  slot(c, -101, -84, 202, 137, 68, "#35363a");
  c.save();
  c.clip();
  c.fillStyle = "#08090b";
  for (let i = -54; i <= 54; i++) {
    for (let j = -36; j <= 36; j++) {
      c.beginPath();
      c.arc(i * 1.94 + (j % 2) * 0.97, j * 1.94 - 15.5, 0.61, 0, pi * 2);
      c.fill();
    }
  }
  c.restore();
  slot(c, -59, -50, 118, 69, 34, "#141518");
  for (let i = 0; i < 120; i++) {
    const a = (i * pi) / 60,
      x = Math.cos(a),
      y = Math.sin(a);
    c.beginPath();
    c.moveTo(48 * x, 22 * y - 15.5);
    c.lineTo(57 * x, 33 * y - 15.5);
    c.strokeStyle = "#56575b";
    c.lineWidth = 0.58;
    c.stroke();
  }
  slot(c, -48, -39, 96, 47, 22, "#0c0c0d");
  emblem(c, 0, -124, 1.12, "#18181b");
  emblem(c, 0, -124, 1.04, "#cb1226");
  // Recessed strip with IEC inlet, audio jack, S Switch, HDMI and DP ports.
  slot(c, -143, 78, 286, 33, 16, "#4b4c50");
  slot(c, -143, 77, 286, 32, 16, "#111215");
  slot(c, -139, 81, 278, 25, 12, "#1b1c20");
  slot(c, -83, 84, 27, 18, 3, "#09090a");
  for (const x of [-78, -70, -62])
    slot(c, x, x === -70 ? 88 : 92, 1.7, 4, 0.4, "#858589");
  for (const x of [-129, -119, -109, 39]) {
    slot(c, x - 4.1, 89.4, 8.2, 8.2, 4.1, "#090a0c");
    if (x === 39) slot(c, x - 2.6, 91, 5.2, 5.2, 2.6, "#737476");
  }
  c.textAlign = "center";
  c.font = "3.6px sans-serif";
  for (const [i, label] of [
    "S",
    "HDMI 1",
    "HDMI 2",
    "HDMI 3",
    "DP",
  ].entries()) {
    const x = 56 + i * 18;
    c.fillStyle = "#77787c";
    c.fillText(label, x, 74);
    slot(c, x - 4, 85, 8, 17, 1.5, "#636569");
    slot(c, x - 3, 86, 6, 15, 1, "#0b0c0f");
    slot(c, x + 0.2, 88, 1.1, 11, 0.35, "#585a61");
  }
}

// The back mould tapers from the pivot to the thin side rails. The bottom
// edge stays deeper than the top edge to accommodate the connector bay.
function depth(x, y) {
  const u = x / (W / 2),
    v = y / (H / 2);
  return (
    -19.35 -
    Math.max(0, 1 - u * u) ** 1.24 * (57.95 - (v > 0 ? 55 : 26) * v * v)
  );
}

function cabinet(root, m) {
  box(root, m.body, W, H, 18.4, 0, 0, -10.2, 1.75);
  const rear = new T.PlaneGeometry(W - 2, H - 2, 72, 48);
  const pos = rear.attributes.position;
  for (let i = 0; i < pos.count; i++) {
    const x = pos.getX(i),
      y = pos.getY(i);
    pos.setXYZ(i, -x, y, depth(x, y));
  }
  rear.computeVertexNormals();
  const back = matte(0xffffff);
  back.map = texture(1728, 1008, rearDetail);
  mesh(root, rear, back, 0, 0, 0);
  for (const sign of [-1, 1]) {
    const geo = new T.PlaneGeometry(W - 2, 1, 72, 1);
    const p = geo.attributes.position;
    const y = sign * (H / 2 - 1);
    for (let i = 0; i < p.count; i++) {
      const x = p.getX(i);
      p.setXYZ(i, x, y, p.getY(i) * sign > 0 ? depth(x, y) : -18);
    }
    geo.computeVertexNormals();
    mesh(root, geo, m.body, 0, 0, 0);
  }
  // The LCD sits behind the bevel, avoiding a floating black rectangle.
  const aperture = new T.Shape();
  const w = W / 2 - 0.8;
  aperture
    .moveTo(-w, TOP - 0.8)
    .lineTo(w, TOP - 0.8)
    .lineTo(w, TOP - H + 0.8)
    .lineTo(-w, TOP - H + 0.8)
    .closePath();
  const cut = new T.Path();
  const u = DW / 2 + 1.6,
    v = DH / 2 + 1.6;
  cut.moveTo(-u, -v).lineTo(u, -v).lineTo(u, v).lineTo(-u, v).closePath();
  aperture.holes.push(cut);
  mould(root, m.body, aperture, 4.2, 0.7, 0, 0, -0.8);
  const panel = new T.MeshBasicMaterial({
    map: texture(1536, 864, wallpaper),
    toneMapped: false,
  });
  mesh(root, new T.PlaneGeometry(DW, DH), panel, 0, 0, 0);
  box(root, m.black, DW + 4, DH + 4, 0.85, 0, 0, -0.5);
  const button = (x, y, r, d, mat) => {
    const b = disc(root, mat, r, d, x, y, depth(x, y) - d * 0.4);
    b.rotation.x = pi / 2;
  };
  for (const x of [158, 183, 208]) {
    button(x, -147, x === 183 ? 9 : 6, 2.4, m.black);
    button(x, -147, 4.7, x === 183 ? 7 : 3.3, m.rim);
  }
  box(root, m.rim, 18, 6, 9, 0, -66, depth(0, -66) - 3.5, 2);
  // Follow the cabinet curve so the retracted headset hook lies flush.
  for (const [width, mat, offset] of [
    [7, m.black, 0.9],
    [4, m.rim, 2],
  ]) {
    const hook = box(root, mat, width, 82, 3, 210, 95, 0, 1.4);
    const p = hook.geometry.attributes.position;
    for (let i = 0; i < p.count; i++) {
      p.setZ(i, p.getZ(i) + depth(210 + p.getX(i), 95 + p.getY(i)) - offset);
    }
  }
  box(root, m.rim, 6.5, 7, 12, 210, 132, depth(210, 132) - 4, 1.8);
  for (const sign of [-1, 1]) {
    for (let i = 0; i < 11; i++)
      box(root, m.black, 0.42, 1.45, 3.8, (sign * W) / 2, -161 + i * 3.2, -14);
    shield(root, m, sign);
  }
}

function shield(root, m, side) {
  const edge = side * (W / 2 + 3.7);
  disc(root, m.black, 4.35, 291, edge, 21, -12);
  disc(root, m.body, 3.45, 252, edge + side * 2, 21, -12);
  for (const y of [155, -113]) {
    box(root, m.body, 16.3, 23.5, 15, edge + side * 2, y, -12, 1.8);
    disc(
      root,
      m.black,
      4.8,
      1.15,
      edge + side * 2,
      y - Math.sign(y) * 11.8,
      -12,
    );
  }
  const wing = new T.Group();
  wing.position.set(edge + side * 3, 167, -12);
  wing.rotation.y = side * 0.34 - pi / 2;
  root.add(wing);
  const profile = new T.Shape();
  profile
    .moveTo(0, 0)
    .lineTo(96, 0)
    .quadraticCurveTo(106, 0, 106, -10)
    .lineTo(106, -232)
    .quadraticCurveTo(106, -244, 95, -250)
    .lineTo(24, -290)
    .quadraticCurveTo(20, -292, 15, -292)
    .lineTo(0, -292)
    .closePath();
  mould(wing, m.wing, profile, 3.6, 0.8, 0, 0, -1);
  box(wing, m.rim, 1.8, 286, 3.9, 2, -146, 0, 0.72);
  mesh(wing, new T.PlaneGeometry(19, 19), m.stamp, 86, -20, -side * 1.88);
}

function foot(root, m) {
  // Low sloping deck with clipped shoulders and a rounded rear tip.
  const edge = new T.Shape();
  edge
    .moveTo(-98, -28)
    .lineTo(98, -28)
    .quadraticCurveTo(108, -28, 108, -18)
    .lineTo(108, 65)
    .quadraticCurveTo(108, 87, 93, 99)
    .lineTo(36, 140)
    .quadraticCurveTo(0, 162, -36, 140)
    .lineTo(-93, 99)
    .quadraticCurveTo(-108, 87, -108, 65)
    .lineTo(-108, -18)
    .quadraticCurveTo(-108, -28, -98, -28);
  const base = mould(root, matte(0x282827), edge, 13, 1.35, 0, FLOOR + 1.35, 0);
  base.rotation.x = -pi / 2;
  const geo = base.geometry,
    p = geo.attributes.position;
  geo.computeBoundingBox();
  const { min, max } = geo.boundingBox;
  for (let i = 0; i < p.count; i++) {
    const z = FRONT - ((p.getY(i) - min.y) * 181.68) / (max.y - min.y);
    const height = 6 + 8 * Math.min(1, (FRONT - z) / 112);
    p.setY(i, -z);
    p.setZ(i, ((p.getZ(i) - min.z) * height) / 13 - 1.35);
  }
  geo.computeVertexNormals();
  geo.computeBoundingBox();
  const top = (z) => FLOOR + 6 + (8 * (FRONT - z)) / 112;
  const plate = (mat, r, h, y) => {
    const d = disc(root, mat, r, h, 0, y, AXIS);
    d.rotation.x = 0.071;
  };
  plate(m.black, 43, 0.78, top(AXIS) + 0.15);
  plate(m.body, 42.4, 0.69, top(AXIS) + 0.49);
  // Cast graduation marks across the front lip and the swivel arc.
  for (let i = -5; i <= 5; i++) {
    const z = FRONT - 7;
    box(
      root,
      m.black,
      0.7,
      0.25,
      i === 0 ? 5.8 : 3.5,
      i * 10,
      top(z) + 0.12,
      z,
    ).rotation.x = 0.071;
  }
  for (let i = -8; i <= 8; i++) {
    const a = (i * pi) / 36,
      z = AXIS + 46 * Math.cos(a);
    const mark = box(
      root,
      m.black,
      0.58,
      0.2,
      i % 4 === 0 ? 4.6 : 2.6,
      46 * Math.sin(a),
      top(z) + 0.1,
      z,
    );
    mark.rotation.set(0.071, a, 0);
  }
}

function column(root, m) {
  const tower = new T.Group();
  tower.rotation.x = tilt;
  tower.position.set(0, FLOOR + 14, AXIS);
  root.add(tower);
  const height = (350.56 - 14) / Math.cos(tilt) - 26.5;
  const coat = 155 / Math.cos(tilt);
  const upright = (w, h, d, y, mat, bevel = 0.55) => {
    const shape = new T.Shape(),
      side = (w - d) / 2,
      r = d / 2 - bevel;
    shape
      .moveTo(-side, r)
      .lineTo(side, r)
      .absarc(side, 0, r, pi / 2, -pi / 2, true)
      .lineTo(-side, -r)
      .absarc(-side, 0, r, -pi / 2, pi / 2, true);
    mould(tower, mat, shape, h, bevel, 0, y + bevel, 0).rotation.x = -pi / 2;
  };
  upright(57, coat + 10, 24, 0, m.rim);
  upright(57.8, 1.8, 24.8, 1.7, m.red, 0.21);
  // The ruler runs up both narrow sides of the telescopic leg.
  const scale = material(0xffffff);
  scale.map = texture(72, 1024, (c) => {
    c.fillStyle = "#26272b";
    c.fillRect(0, 0, 72, 1024);
    c.textAlign = "center";
    c.font = "23px sans-serif";
    c.fillStyle = "#828387";
    for (let i = 0; i < 16; i++) {
      const y = 980 - i * 62;
      c.fillRect(2, y, 19, 2);
      c.fillRect(2, y - 31, 10, 2);
      c.fillText(i + 1, 47, y + 8);
    }
  });
  for (const x of [-1, 1]) {
    const ruler = mesh(
      tower,
      new T.PlaneGeometry(9, 161),
      scale,
      x * 28.55,
      94,
      0,
    );
    ruler.rotation.y = (x * pi) / 2;
  }
  // The outer extrusion surrounds the bearing; the slot at its top is open.
  upright(66, height, 30, coat, m.rim, 0.85);
  const end = coat + height;
  box(tower, m.rim, 60, 30, 14.4, 0, end + 10, -7.5, 7.1);
  upright(66, 9, 30, end + 17.5, m.rim);
  upright(66.2, 2.5, 30.2, coat - 0.7, m.black, 0.25);
  const wordmark = material(0xffffff);
  wordmark.map = texture(196, 64, (c) => {
    c.fillStyle = "#262626";
    c.fillRect(0, 0, 196, 64);
    c.font = "bold 51px sans-serif";
    c.textAlign = "center";
    c.fillStyle = "#121214";
    c.fillText("BenQ", 98, 51);
  });
  mesh(
    tower,
    new T.PlaneGeometry(27, 8.8),
    wordmark,
    0,
    end + 10,
    -14.86,
  ).rotation.y = pi;
  // Cable guide behind the movable sleeve.
  const loop = new T.Shape();
  loop.absellipse(0, 0, 24, 14, 0, 2 * pi, false);
  const opening = new T.Path();
  opening.absellipse(0, 0, 20, 10, 0, 2 * pi, true);
  loop.holes.push(opening);
  mould(tower, m.body, loop, 10, 0.75, 0, coat + 11, -27).rotation.x = -pi / 2;
  for (const side of [-1, 1]) {
    box(tower, m.black, 2, 16, 8, side * 32, coat + 21, 0, 0.93);
    box(tower, m.body, 2.25, 12.5, 6.3, side * 32.4, coat + 20, 0, 1.06);
  }
  // Horizontal knuckle bridging the rear pivot and the sloped tower.
  box(root, m.black, 85, 40, 13, 0, 15, -81.5, 6);
  box(root, m.body, 74, 25, 42, 0, 15, -102, 9);
  box(root, m.rim, 61, 23, 46, 0, 15, -125, 8);
}

// The monitor is rigid. Batch all repeating details once, keeping the host's
// existing model transform, picking and geometry disposal contracts intact.
export function monitor(root) {
  const assembly = new T.Group();
  const m = {
    body: matte(0x434342),
    rim: material(0x262626, 0.48, 0.12),
    wing: matte(0x444443),
    black: material(0x0b0c0e),
    red: material(0xab0c1a, 0.45, 0.2),
    stamp: new T.MeshBasicMaterial({
      map: texture(96, 96, (c) => emblem(c, 48, 48, 2, "#18191d")),
      transparent: true,
      opacity: 0.52,
      depthWrite: false,
      side: T.DoubleSide,
      forceSinglePass: true,
    }),
  };
  cabinet(assembly, m);
  foot(assembly, m);
  column(assembly, m);
  assembly.updateMatrixWorld(true);
  const batches = new Map();
  assembly.traverse((node) => {
    if (!node.isMesh) return;
    const mat = node.material;
    if (!batches.has(mat)) batches.set(mat, []);
    const geo = node.geometry.index
      ? node.geometry.toNonIndexed()
      : node.geometry;
    batches.get(mat).push(geo.applyMatrix4(node.matrixWorld));
  });
  for (const [mat, geos] of batches) {
    const combined = geos.length > 1 ? mergeGeometries(geos) : geos[0];
    mesh(root, combined, mat, 0, 0, 0);
  }
  return { buttons: [] };
}
