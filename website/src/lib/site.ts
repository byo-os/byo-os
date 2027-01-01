export const repo = "https://github.com/byo-os/byo-os";

const base = import.meta.env.BASE_URL.replace(/\/$/, "");
/** An address on this site, wherever it is */
export const to = (path: string) => base + path;

export const menu = [
  { label: "Features", path: "/" },
  { label: "Tech Specs", path: "/specs/" },
  { label: "Try It", path: "/try/" },
  { label: "Protocol", path: "/protocol/" },
  { label: "BYO Native", path: "/native/" },
  { label: "Docs", path: "/docs/" },
  { label: "Developers", path: "/developers/" },
];
