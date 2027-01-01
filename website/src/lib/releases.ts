import { getCollection } from "astro:content";
/** All versions, the newest first */
export const releases = async () => (await getCollection("releases")).sort((a, b) => b.data.version.localeCompare(a.data.version, "en", { numeric: true }));
export const day = (d?: Date) => d ? d.toLocaleDateString("en-US", { day: "numeric", month: "long", year: "numeric", timeZone: "UTC" }) : "Not released yet";
