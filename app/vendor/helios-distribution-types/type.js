// helios-distribution-types spec: plain CommonJS, wrapped so it fills window.rlTypes (a bare `var Type` would clash with `const { Type } = require(...)` in the renderer scripts).
window.rlTypes = window.rlTypes || {};
(function (exports) {
"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
exports.TypeMetadata = exports.Type = void 0;
var Type;
(function (Type) {
    Type["Library"] = "Library";
    Type["ForgeHosted"] = "ForgeHosted";
    Type["Forge"] = "Forge";
    Type["Fabric"] = "Fabric";
    Type["LiteLoader"] = "LiteLoader";
    Type["ForgeMod"] = "ForgeMod";
    Type["FabricMod"] = "FabricMod";
    Type["LiteMod"] = "LiteMod";
    Type["File"] = "File";
    Type["VersionManifest"] = "VersionManifest";
})(Type || (exports.Type = Type = {}));
exports.TypeMetadata = {
    Library: {
        id: Type.Library,
        defaultExtension: 'jar'
    },
    /**
     * @deprecated Will be replaced by Types.Forge.
     */
    ForgeHosted: {
        id: Type.ForgeHosted,
        defaultExtension: 'jar'
    },
    Forge: {
        id: Type.Forge,
        defaultExtension: 'jar'
    },
    Fabric: {
        id: Type.Fabric,
        defaultExtension: 'jar'
    },
    LiteLoader: {
        id: Type.LiteLoader,
        defaultExtension: 'jar'
    },
    ForgeMod: {
        id: Type.ForgeMod,
        defaultExtension: 'jar'
    },
    FabricMod: {
        id: Type.FabricMod,
        defaultExtension: 'jar'
    },
    LiteMod: {
        id: Type.LiteMod,
        defaultExtension: 'litemod'
    },
    File: {
        id: Type.File
    },
    VersionManifest: {
        id: Type.VersionManifest,
        defaultExtension: 'json'
    }
};

})(window.rlTypes);
