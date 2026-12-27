import { artwork, file, widths } from "./illustrations.mjs";

export function Illustration({ name, asset, sizes, ...props }) {
  const set = widths(name).map((w) => asset(file(name, w)) + " " + w + "w").join(", ");
  return <picture>
    <source type="image/webp" srcSet={set} sizes={sizes} />
    <img {...artwork[name]} {...props} src={asset(name + ".png")} />
  </picture>;
}
