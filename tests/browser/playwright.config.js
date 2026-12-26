'use strict';
const { defineConfig } = require('@playwright/test');

module.exports = defineConfig({
  testDir: __dirname,
  testMatch: '*.spec.js',
  outputDir: '../../target/playwright', // ignored by git
  forbidOnly: !!process.env.CI,
  fullyParallel: true,
  use: { viewport: { width: 1280, height: 800 } }
});
