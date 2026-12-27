import { expect, test, type App } from "./harness/fixtures";

/** How bright the background of the page is, from 0 to 255. */
const brightness = (app: App) =>
  app.run(`
    const context = document.createElement("canvas").getContext("2d");
    context.fillStyle = getComputedStyle(document.body).backgroundColor;
    context.fillRect(0, 0, 1, 1);
    const [red, green, blue] = context.getImageData(0, 0, 1, 1).data;
    return (red + green + blue) / 3;
  `) as Promise<number>;

for (const { system, theme, chosen, overruled } of [
  { system: "light", theme: "Adwaita", chosen: "Dark", overruled: "dark" },
  { system: "dark", theme: "Adwaita:dark", chosen: "Light", overruled: "light" },
]) {
  test(`on a ${system} desktop the page starts light and follows System when chosen`, async ({
    world,
  }) => {
    // The start script of the AppImage sets the theme itself and takes a wish in the second variable.
    const app = await world.start({ GTK_THEME: theme, APPIMAGE_GTK_THEME: theme });
    const is = async (colors: string) => {
      const value = expect.poll(() => brightness(app));
      await (colors === "dark" ? value.toBeLessThan(80) : value.toBeGreaterThan(180));
    };
    await is("light");
    await app.click("radio", "System");
    await is(system);
    await app.click("radio", chosen);
    await is(overruled);
    await app.click("radio", "System");
    await is(system);
  });
}
