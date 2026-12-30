jest.mock("expo", () => {
  const expo = jest.requireActual("expo");
  return {
    ...expo,
    requireNativeModule: (name: string) =>
      name === "Mayoli"
        ? jest.requireActual("./mayoli").nativeModule
        : expo.requireNativeModule(name),
  };
});
