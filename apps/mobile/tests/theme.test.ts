import { colors } from "../src/theme";

const luminance = (color: string) => {
  const [red = 0, green = 0, blue = 0] = [1, 3, 5]
    .map((start) => Number.parseInt(color.slice(start, start + 2), 16) / 255)
    .map((part) => (part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4));
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
};

const contrast = (one: string, other: string) => {
  const [dark = 0, light = 0] = [luminance(one), luminance(other)].sort((a, b) => a - b);
  return (light + 0.05) / (dark + 0.05);
};

const { accent, accentPressed, border, muted, onAccent, page, pressed, surface, text } = colors;

test.each([
  [text, page],
  [text, surface],
  [text, pressed],
  [muted, page],
  [muted, surface],
  [muted, pressed],
  [onAccent, accent],
  [onAccent, accentPressed],
])("text %s stays readable on %s", (ink, paper) => {
  expect(contrast(ink, paper)).toBeGreaterThanOrEqual(4.5);
});

test.each([
  [border, page],
  [border, surface],
  [border, pressed],
  [accent, surface],
])("control %s stays visible on %s", (edge, paper) => {
  expect(contrast(edge, paper)).toBeGreaterThanOrEqual(3);
});
