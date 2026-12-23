const pkg = (overrides = {}) => ({
  entry: ['tasks/*.ts'],
  ...overrides,
});

export default {
  workspaces: {
    '.': { entry: ['knip.ts'] },
    'packages/one': pkg(),
    'packages/two': pkg({ ignoreDependencies: ['kept-lib'] }),
  },
};
