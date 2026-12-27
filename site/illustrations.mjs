export const artwork = {
  ulx: { width: 1512, height: 1040 },
  zowie: { width: 1620, height: 971 },
};
export const widths = (name) => [480, 960, artwork[name].width];
export const file = (name, width) => name + "-" + width + ".webp";
