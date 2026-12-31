const { join } = require("node:path");
const { getDefaultConfig } = require("expo/metro-config");
const { FileStore } = require("metro-cache");

const config = getDefaultConfig(__dirname);
config.cacheStores = [new FileStore({ root: join(__dirname, "node_modules/.cache/metro") })];

module.exports = config;
