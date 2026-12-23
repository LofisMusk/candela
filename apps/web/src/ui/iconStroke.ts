/**
 * The stroke of an icon in units of its 24 px grid: 1.5 px on screen, so that the
 * 24 px icons of the side bars are not bolder than the 18 px ones of the toolbar.
 * Never more than Lucide's own 2 units, or small icons fill up.
 */
export const iconStroke = (size: number): number => Math.min(2, (1.5 * 24) / size);
