import { defineTool } from "$lib/tool";
import Page from "./VirusScan.svelte";

export default defineTool({
  id: "virus",
  label: "Virus scan",
  section: "tools",
  order: 36,
  icon: "M12 3 5 6v5c0 4.5 3 8.3 7 10 4-1.7 7-5.5 7-10V6zM9.5 9.5l5 5M14.5 9.5l-5 5",
  color: "var(--warn)",
  sources: ["clamav", "clamui", "glib", "polkit"],
  page: Page,
});
