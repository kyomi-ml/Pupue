// Finalmouse UltralightX Lion, mm. Origin at front on the desk. See docs/ULX.md.
import * as T from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";
import { mergeGeometries } from "three/examples/jsm/utils/BufferGeometryUtils.js";
export const LION = Object.freeze({
  length: 121.3,
  width: 62,
  height: 37,
  grip: 56.8,
});
const { sin, cos, abs, PI, pow, max, min } = Math;
const sq = (x) => x * x;
const smooth = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x));
// Shape-preserving Hermite sections keep the crest and waist at their stations.
function curve(...points) {
  const d = points
    .slice(1)
    .map(([x, y], i) => (y - points[i][1]) / (x - points[i][0]));
  const tangent = points.map((_, i) =>
    !i
      ? d[0]
      : i === d.length
        ? d[i - 1]
        : d[i] * d[i - 1] > 0
          ? (2 * d[i] * d[i - 1]) / (d[i] + d[i - 1])
          : 0,
  );
  return (x) => {
    let n = 1;
    while (n < points.length - 1 && points[n][0] < x) n++;
    const [u, a] = points[n - 1],
      [v, b] = points[n];
    const t = min(1, max(0, (x - u) / (v - u)));
    return (
      a +
      (b - a) * smooth(t) +
      (v - u) * t * (1 - t) * ((1 - t) * tangent[n - 1] - t * tangent[n])
    );
  };
}
const crest = curve(
  [0, 17.4],
  [5, 18.3],
  [15, 20.8],
  [29, 25.9],
  [45, 31.9],
  [57, 35.2],
  [70, 37],
  [79, 36.4],
  [88, 34.4],
  [101, 29.3],
  [111, 22.7],
  [117, 16.3],
  [120, 11.6],
  [121.3, 7.3],
);
const span = curve(
  [0, 28.6],
  [12, 29.7],
  [24, 29.6],
  [42, 28.85],
  [54, 28.4],
  [62, 28.65],
  [80, 30.05],
  [94, 31],
  [101, 30.64],
  [109, 28.7],
  [121.3, 23.5],
);
const belt = curve(
  [0, 12.9],
  [16, 14.4],
  [34, 17.3],
  [56, 20.8],
  [70, 21.5],
  [86, 19.5],
  [100, 15.2],
  [110, 10.1],
  [121.3, 7.3],
);
// u on the centre line, v the transverse station. The nose and tail wrap around the sides.
function roof(u, v) {
  const q = abs(v) / 36;
  const x =
    u +
    11.45 * pow(q, 5) * smooth(1 - u / 26) -
    20.7 * sq(q) * smooth((u - 80) / 41.3);
  const w = span(x);
  const m = 1.38 * q;
  const z = ((w * sin(m)) / sin(1.38)) * Math.sign(v);
  const valley = 1.25 * sq(sin(PI * q)) * smooth(1 - u / 54);
  const roll = (1 - cos(m)) / (1 - cos(1.38));
  const y = crest(u) + (belt(x) - crest(u)) * pow(roll, 1.68) - valley;
  return [x, y, z];
}
const material = (color, roughness = 0.45, metalness = 0.1) =>
  new T.MeshStandardMaterial({
    color,
    roughness,
    metalness,
    side: T.DoubleSide,
  });
const part = (parent, geometry, mat, x = 0, y = 0, z = 0) => {
  const mesh = new T.Mesh(geometry, mat);
  mesh.position.set(x, y, z);
  parent.add(mesh);
  return mesh;
};
const block = (parent, mat, x, y, z, w, h, d, r) =>
  part(parent, new RoundedBoxGeometry(w, h, d, 3, r), mat, x, y, z);
// Curved honeycomb panels. The through-holes, chamfers and inside walls are geometry.
// Adjacent cells share analytically evaluated normals so that flat light does not reveal the tiling.
function skin(
  group,
  mat,
  point,
  from,
  to,
  left,
  right,
  cut = () => false,
  step = 6,
  spacing = 6.9,
) {
  const coords = [],
    normals = [],
    faces = [];
  const vec = (u, v) => new T.Vector3(...point(u, v));
  function vertex(u, v, depth = 0, tilt = 0, angle = 0) {
    const p = vec(u, v);
    const du = vec(u + 0.007, v)
      .sub(vec(u - 0.007, v))
      .normalize();
    const dv = vec(u, v + 0.007)
      .sub(vec(u, v - 0.007))
      .normalize();
    const normal = new T.Vector3().crossVectors(dv, du).normalize();
    p.addScaledVector(normal, -depth);
    if (tilt)
      normal
        .multiplyScalar(1 - tilt)
        .addScaledVector(du, -tilt * cos(angle))
        .addScaledVector(dv, -tilt * sin(angle))
        .normalize();
    coords.push(...p.toArray());
    normals.push(...normal.toArray());
    return coords.length / 3 - 1;
  }
  const face = (a, b, c, d) => faces.push(a, c, b, a, d, c);
  const count = Math.ceil((to - from) / step);
  const du = (to - from) / count;
  for (let row = 0; row < count; row++) {
    const u = from + (row + 0.5) * du;
    const borders = [left];
    let edge = left + (row % 2 ? spacing / 2 : spacing);
    for (; edge < right - 0.001; edge += spacing) borders.push(edge);
    borders.push(right);
    for (let col = 0; col < borders.length - 1; col++) {
      const v = (borders[col] + borders[col + 1]) / 2;
      const dv = borders[col + 1] - borders[col];
      const hole = dv >= spacing - 0.1 && cut(u, v, row, col);
      if (!hole) {
        const n = 3;
        let prev;
        for (let i = 0; i <= n; i++) {
          const ids = [];
          for (let j = 0; j <= n; j++) {
            ids.push(vertex(u + du * (i / n - 0.5), v + dv * (j / n - 0.5)));
            if (i && j) face(prev[j - 1], ids[j - 1], ids[j], prev[j]);
          }
          prev = ids;
        }
        continue;
      }
      const outside = [],
        lip = [],
        rim = [],
        wall = [],
        inside = [];
      // Each of the six corners has an eased return into the next flat.
      for (let i = 0; i < 6; i++)
        for (const f of [-0.08, 0.08, 0.5]) {
          const a = (PI * i) / 3,
            b = a + (PI / 3) * Math.sign(f);
          const x = cos(a) * (1 - abs(f)) + cos(b) * abs(f),
            y = sin(a) * (1 - abs(f)) + sin(b) * abs(f);
          const k = 0.5 / max(abs(x), abs(y));
          const angle = Math.atan2(y, x);
          const corner = f === 0.5 && i % 3 !== 1;
          outside.push(
            vertex(
              u + du * (corner ? 0.5 * Math.sign(x) : x * k),
              v + dv * (corner ? 0.5 * Math.sign(y) : y * k),
            ),
          );
          const edge = (r, d, t) =>
            vertex(u + du * x * r, v + dv * y * r * 0.89, d, t, angle);
          lip.push(edge(0.467, 0, 0));
          rim.push(edge(0.441, 0.055, 0.34));
          wall.push(edge(0.427, 0.16, 0.91));
          inside.push(edge(0.419, 1.12, 1));
        }
      for (const [a, b] of [
        [outside, lip],
        [lip, rim],
        [rim, wall],
        [wall, inside],
      ]) {
        for (let i = 0; i < a.length; i++) {
          const j = (i + 1) % a.length;
          face(a[i], a[j], b[j], b[i]);
        }
      }
    }
  }
  const geom = new T.BufferGeometry();
  geom.setAttribute("position", new T.Float32BufferAttribute(coords, 3));
  geom.setAttribute("normal", new T.Float32BufferAttribute(normals, 3));
  geom.setIndex(faces);
  return part(group, geom, mat);
}
function ribbon(parent, mat, path, width = 0.35) {
  const line = new T.CatmullRomCurve3(
    path.map(([x, z]) => new T.Vector3(...roof(x, z))),
  );
  return part(parent, new T.TubeGeometry(line, 18, width / 2, 6, false), mat);
}
function border(group, mat, surface, u0, u1, v0, v1, drop) {
  const points = [];
  for (let i = 0; i <= 96; i++) {
    const t = i / 96,
      p = surface(u0 + (u1 - u0) * t, v0 + (v1 - v0) * t);
    points.push(...p, p[0], p[1] - drop, p[2]);
  }
  const g = new T.BufferGeometry(),
    indices = [];
  for (let k = 0; k < 192; k += 2)
    indices.push(k, k + 1, k + 2, k + 2, k + 1, k + 3);
  g.setAttribute("position", new T.Float32BufferAttribute(points, 3));
  g.setIndex(indices);
  g.computeVertexNormals();
  part(group, g, mat);
}
function wheelAt(root, dark, steel, paint) {
  const wheel = new T.Group();
  wheel.position.set(22.9, 19.8, 0);
  root.add(wheel);
  const disc = (r, w, m) => {
    part(wheel, new T.CylinderGeometry(r, r, w, 72), m).rotation.x = PI / 2;
  };
  disc(9.12, 7.4, dark);
  disc(8.96, 7.85, steel);
  disc(8.13, 8, paint);
  disc(9.52, 6.35, paint);
  const teeth = [];
  for (let i = 0; i < 56; i++) {
    const a = (PI * i) / 28;
    for (const side of [-1, 1]) {
      const tread = new T.BoxGeometry(0.37, 0.48, 3.07);
      tread.rotateX(side * 0.26);
      tread.translate(9.56, 0, side * 1.52);
      tread.rotateZ(a);
      teeth.push(tread);
    }
  }
  part(wheel, mergeGeometries(teeth), dark);
  return wheel;
}
export function lion(root) {
  const paint = material(0x242528, 0.54, 0.11),
    edge = material(0x141519, 0.5),
    steel = material(0xb1b5b9, 0.31, 0.7);
  const graphite = material(0x171719, 0.75, 0.03),
    dark = material(0x090a0d, 0.72, 0.03),
    pcb = material(0x101212, 0.75);
  const wall = (u, t) => {
    const [x, y, z] = roof(u, 36);
    const inward = 1.3 * sq(1 - t) + 0.24 * sin(t * PI);
    return [x, 1.08 + t * (y - 1.08), z - inward];
  };
  const knobs = [],
    pads = [];
  for (const sign of [-1, 1]) {
    const wing = new T.Group();
    root.add(wing);
    wing.scale.z = sign;
    // Main keys are separate shells, with recessed wheel channel and a curved hinge.
    const key = new T.Group();
    wing.add(key);
    pads.push(key);
    const keyTop = (u, v) =>
      roof(
        u + 0.26 - 4.35 * pow(v / 36, 3) * smooth((u - 26) / 28),
        v + 0.8 * smooth((u - 32) / 16) * (1 - v / 36),
      );
    skin(
      key,
      paint,
      keyTop,
      0,
      55,
      4.7,
      36,
      (x, v) => x > 38 && v < 31 && v > 7 && x < 54,
      5.55,
      6.2,
    );
    for (const [a, b, c, d] of [
      [0, 0, 4.7, 36],
      [55, 55, 4.7, 36],
      [0, 55, 4.7, 4.7],
      [0, 55, 36, 36],
    ])
      border(key, edge, keyTop, a, b, c, d, 1.07);
    const gutter = (u, v) => roof(u, v);
    skin(wing, graphite, gutter, 0.22, 55.55, 0, 4.12, undefined, 2.4, 1.9);
    border(wing, edge, gutter, 0.22, 55.55, 4.12, 4.12, 1.35);
    for (const line of [
      [
        [2, 6],
        [24, 6],
        [33, 7],
        [37, 12],
        [39, 28],
      ],
      [
        [8, 28],
        [19, 27],
        [24, 26],
        [28, 22],
      ],
      [
        [6, 7.2],
        [22, 7.4],
        [32, 9],
        [36, 16],
      ],
    ]) {
      ribbon(key, edge, line, 0.41);
    }
    for (const line of [
      [
        [6, 28],
        [15, 27.5],
        [19.1, 26.8],
        [21.4, 24.5],
      ],
      [
        [19, 26],
        [21, 25],
        [24.7, 21.8],
      ],
    ])
      ribbon(key, steel, line, 0.79);
    ribbon(
      wing,
      steel,
      [
        [37, 3.55],
        [40.6, 1.05],
        [42.2, 0],
        [43.8, 1.05],
        [47.4, 3.55],
      ],
      1.07,
    );
    ribbon(
      wing,
      edge,
      [
        [36, 4.15],
        [42.2, 0.52],
        [48.4, 4.15],
      ],
      0.46,
    );
    const skirt = (u, v) => wall(u, 1 - v / 20);
    skin(
      wing,
      paint,
      skirt,
      0,
      121.3,
      0,
      20,
      (u, v) => u > 5 && u < 109 && !(sign === 1 && v < 7 && u > 25 && u < 77),
      6.1,
      6.5,
    );
    border(wing, edge, skirt, 0, 121.3, 20, 20, 0.34);
    const cap = (u, v) =>
      roof(u - 4.35 * pow(abs(v) / 36, 3) * smooth((88 - u) / 32), v);
    if (sign === 1) {
      const deck = skin(
        root,
        paint,
        cap,
        55.95,
        121.3,
        -36,
        36,
        (u, v) => u < 114 && abs(v) < 32 && (u < 104 || abs(v) < 23),
        6.57,
        7.2,
      );
      deck.name = "Lion · palm shell";
      border(root, edge, cap, 55.95, 55.95, -36, 36, 1.1);
      skin(
        root,
        graphite,
        (v, t) => {
          const [x, y, z] = roof(121.3, v);
          return [
            x - 0.08 - 1.6 * sq(1 - t),
            1.01 + t * (y - 1.01),
            z * (0.948 + 0.052 * t),
          ];
        },
        -36,
        36,
        0,
        1,
        undefined,
        1.5,
        0.19,
      );
    }
    // Frontal lower shell and rear rim.
    skin(
      wing,
      graphite,
      (v, t) => {
        const [x, y, z] = roof(0, v);
        return [x + 0.2 * (1 - t), 8.35 + (y - 8.35) * t, z];
      },
      0,
      36,
      0,
      1,
      undefined,
      2,
      0.21,
    );
    const foot = (x, z) => block(wing, graphite, x, 0.52, z, 16, 1.04, 8, 1);
    foot(16, 18);
    foot(99, 17.6);
  }
  for (const [x, y, angle] of [
    [41.7, 15.4, 0.155],
    [60.4, 17.62, 0.056],
  ]) {
    block(root, dark, x, y, 27.95, 19.8, 6.3, 1.7, 0.85).rotation.z = angle;
    const k = block(root, graphite, x, y, 28.97, 17.99, 4.48, 2.81, 1.12);
    k.rotation.z = angle;
    knobs.push(k);
  }
  for (const sign of [-1, 1]) {
    const shade = block(root, edge, 23, 21.5, sign * 4.29, 22, 3.5, 0.4, 0.18);
    shade.rotation.z = 0.36;
  }
  const wheel = wheelAt(root, dark, steel, graphite);
  block(root, edge, 2.1, 1.96, 0, 3.8, 1.9, 14, 1);
  // Undertray, PCB, switches and tracking aperture seen through the shell.
  skin(
    root,
    graphite,
    (u, v) => {
      const [x, , z] = roof(u, v);
      return [0.9 + x * 0.981, 1.03, -z * 0.956];
    },
    0,
    121.3,
    -36,
    36,
    (u, v) => u > 15 && u < 109 && (abs(v) > 13 || u < 36 || u > 82),
    6.5,
    7.2,
  );
  block(root, pcb, 54, 4.6, 0, 88, 1.38, 40, 1.4);
  block(root, dark, 57, 9.85, 0, 78, 10.5, 26, 3);
  block(root, graphite, 100, 6.1, 0, 15, 9.2, 15, 1);
  // Close the tapered front below the two keys, except for the USB recess.
  for (const side of [-1, 1]) {
    const front = (v, t) => {
      const [x, y, z] = roof(0, v);
      return [x + 0.32, 1.08 + (y - 2.2) * t, side * z * (0.96 + 0.04 * t)];
    };
    skin(root, graphite, front, 4.3, 36, 0, 1, undefined, 3, 0.24);
  }
  block(root, edge, 62, 7.95, 0, 23, 6, 22, 2);
  block(root, dark, 62, 1.2, 0, 14, 0.9, 12, 0.85);
  block(root, edge, 93, 9, 0, 27, 6.8, 22, 1.8);
  for (const side of [-1, 1]) {
    block(root, dark, 25, 11, side * 15, 14, 10.5, 7, 1);
    block(root, steel, 25, 16.2, side * 15, 4, 1.2, 2, 0.5);
    block(root, graphite, 74, 10, side * 19, 3, 14, 3, 0.8);
  }
  block(root, edge, 1.9, 5.85, 0, 3.8, 6.8, 13.4, 1.9);
  block(root, steel, 0.44, 5.86, 0, 0.7, 4.25, 10, 1.8);
  block(root, dark, 0.19, 5.86, 0, 0.36, 3.87, 9.54, 1.75);
  block(root, graphite, 0.07, 5.86, 0, 0.1, 0.76, 6.32, 0.19);
  return { buttons: [pads[1], wheel, pads[0], ...knobs], wheel };
}
