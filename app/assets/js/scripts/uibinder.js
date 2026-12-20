/**
 * Initialize UI functions which depend on internal modules.
 * Loaded after core UI functions are initialized in uicore.js.
 */
// Requirements
const path = rl.path;
const { Type } = rl.types;

const AuthManager = rl.auth;
const ConfigManager = rl.config;
const DistroAPI = rl.DistroAPI;

let rscShouldLoad = false;
let fatalStartupError = false;

// Mapping of each view to their container IDs.
const VIEWS = {
  landing: "#landingContainer",
  loginOptions: "#loginOptionsContainer",
  settings: "#settingsContainer",
  waiting: "#waitingContainer",
};

// The currently shown view container.
let currentView;

/**
 * Switch launcher views.
 *
 * @param {string} current The ID of the current view container.
 * @param {*} next The ID of the next view container.
 * @param {*} currentFadeTime Optional. The fade out time for the current view.
 * @param {*} nextFadeTime Optional. The fade in time for the next view.
 * @param {*} onCurrentFade Optional. Callback function to execute when the current
 * view fades out.
 * @param {*} onNextFade Optional. Callback function to execute when the next view
 * fades in.
 */
function switchView(
  current,
  next,
  currentFadeTime = 500,
  nextFadeTime = 500,
  onCurrentFade = () => {},
  onNextFade = () => {},
) {
  currentView = next;
  $(`${current}`).fadeOut(currentFadeTime, async () => {
    await onCurrentFade();
    $(`${next}`).fadeIn(nextFadeTime, async () => {
      await onNextFade();
    });
  });
}

/**
 * Get the currently shown view container.
 *
 * @returns {string} The currently shown view container.
 */
function getCurrentView() {
  return currentView;
}

let skippedModsAccepted = false;

// Mods the distribution could not resolve (e.g. GitHub rate limit) are left out of it: let the user decide.
function warnSkippedMods(data) {
  const mods = (data.rawDistribution.skippedMods || []).map((m) => `<br>• ${String(m).replace(/</g, "&lt;")}`).join("");
  const close = () => rl.window.close();
  const enter = () => {
    skippedModsAccepted = true;
    toggleOverlay(false);
    showMainUI(data);
  };
  setTimeout(() => {
    $("#loadingContainer").fadeOut(250, () => {
      document.getElementById("overlayContainer").style.background = "none";
      setOverlayContent(
        Lang.queryJS("uibinder.startup.skippedModsTitle"),
        Lang.queryJS("uibinder.startup.skippedModsMessage") + "<br>" + mods,
        Lang.queryJS("uibinder.startup.closeLauncher"),
        Lang.queryJS("uibinder.startup.enterAnyway"),
      );
      setOverlayHandler(close);
      setDismissHandler(() => {
        setOverlayContent(
          Lang.queryJS("uibinder.startup.skippedModsWarnTitle"),
          Lang.queryJS("uibinder.startup.skippedModsWarnMessage"),
          Lang.queryJS("uibinder.startup.closeLauncher"),
          Lang.queryJS("uibinder.startup.enterAnyway"),
        );
        setDismissHandler(enter);
      });
      toggleOverlay(true, true);
    });
  }, 750);
}

// Bundled 0.jpg is the offline fallback; a random image from the CDN manifest replaces it once it has loaded.
const BACKGROUNDS_URL = "https://cdn.redllamaaa.uk/launcher/backgrounds/";
function applyBackground() {
  document.body.style.backgroundImage = "url('assets/images/backgrounds/0.jpg')";
  fetch(BACKGROUNDS_URL + "index.json", { cache: "no-cache" })
    .then((r) => r.json())
    .then((names) => {
      const url = BACKGROUNDS_URL + encodeURIComponent(names[Math.floor(Math.random() * names.length)]);
      const img = new Image();
      img.onload = () => { document.body.style.backgroundImage = `url('${url}')`; };
      img.src = url;
    })
    .catch(() => {});
}

async function showMainUI(data) {
  if (!skippedModsAccepted && (data.rawDistribution.skippedMods || []).length) {
    return warnSkippedMods(data);
  }
  if (!isDev) {
    loggerAutoUpdater.info("Initializing..");
    rl.updater.action("initAutoUpdater", ConfigManager.getAllowPrerelease());
  }

  if (data.rawDistribution.fromCache) {
    document.getElementById("offlineBannerText").textContent = Lang.queryJS("uibinder.startup.offlineBanner");
    document.getElementById("offlineBanner").style.display = "flex";
    document.getElementById("offlineBannerClose").onclick = () => (document.getElementById("offlineBanner").style.display = "none");
  }
  updateSelectedServer(data.getServerById(ConfigManager.getSelectedServer()));
  refreshServerStatus();
  {
    applyBackground();
    $("#main").show();

    const isLoggedIn = Object.keys(ConfigManager.getAuthAccounts()).length > 0;

    // If this is enabled in a development environment we'll get ratelimited.
    // The relaunch frequency is usually far too high.
    if (!isDev && isLoggedIn) {
      validateSelectedAccount();
    }

    const mainServ = data.getServerById(ConfigManager.getSelectedServer());
    if (isLoggedIn) {
      currentView = VIEWS.landing;
      $(VIEWS.landing).fadeIn(200);
      showLauncherChangelog().then(() => showPackChangelog(mainServ));
    } else {
      loginOptionsCancelEnabled(false);
      loginOptionsViewOnLoginSuccess = VIEWS.landing;
      loginOptionsViewOnLoginCancel = VIEWS.loginOptions;
      currentView = VIEWS.loginOptions;
      $(VIEWS.loginOptions).fadeIn(200);
    }

    $("#loadingContainer").fadeOut(200, () => {
      $("#loadSpinnerImage").removeClass("rotating");
    });
    // The settings view is not visible at startup: build it once the first frame has painted (WebKitGTK has no requestIdleCallback).
    setTimeout(() => prepareSettings(true).catch((e) => loggerUICore.error("prepareSettings failed", e)), 50);
  }
  // Disable tabbing to the news container.
  initNews().then(() => {
    $("#newsContainer *").attr("tabindex", "-1");
  });
}

function showFatalStartupError() {
  setTimeout(() => {
    $("#loadingContainer").fadeOut(250, () => {
      document.getElementById("overlayContainer").style.background = "none";
      setOverlayContent(
        Lang.queryJS("uibinder.startup.fatalErrorTitle"),
        Lang.queryJS("uibinder.startup.fatalErrorMessage"),
        Lang.queryJS("uibinder.startup.closeButton"),
      );
      setOverlayHandler(() => {
        const window = rl.window;
        window.close();
      });
      toggleOverlay(true);
    });
  }, 750);
}

/**
 * Common functions to perform after refreshing the distro index.
 *
 * @param {Object} data The distro index object.
 */
function onDistroRefresh(data) {
  if (!data.rawDistribution.fromCache) document.getElementById("offlineBanner").style.display = "none"; // reached the server after all
  updateSelectedServer(data.getServerById(ConfigManager.getSelectedServer()));
  refreshServerStatus();
  initNews();
  syncModConfigurations(data);
  ensureJavaSettings(data);
}

/**
 * Sync the mod configurations with the distro index.
 *
 * @param {Object} data The distro index object.
 */
function syncModConfigurations(data) {
  const syncedCfgs = [];

  for (let serv of data.servers) {
    const id = serv.rawServer.id;
    const mdls = serv.modules;
    const cfg = ConfigManager.getModConfiguration(id);

    if (cfg != null) {
      const modsOld = cfg.mods;
      const mods = {};

      for (let mdl of mdls) {
        const type = mdl.rawModule.type;

        if (
          type === Type.FabricMod
        ) {
          if (!mdl.required.value) {
            const mdlID = mdl.getVersionlessMavenIdentifier();
            if (modsOld[mdlID] == null) {
              mods[mdlID] = scanOptionalSubModules(mdl.subModules, mdl);
            } else {
              mods[mdlID] = mergeModConfiguration(
                modsOld[mdlID],
                scanOptionalSubModules(mdl.subModules, mdl),
                false,
              );
            }
          } else {
            if (mdl.subModules.length > 0) {
              const mdlID = mdl.getVersionlessMavenIdentifier();
              const v = scanOptionalSubModules(mdl.subModules, mdl);
              if (typeof v === "object") {
                if (modsOld[mdlID] == null) {
                  mods[mdlID] = v;
                } else {
                  mods[mdlID] = mergeModConfiguration(modsOld[mdlID], v, true);
                }
              }
            }
          }
        }
      }

      syncedCfgs.push({
        id,
        mods,
      });
    } else {
      const mods = {};

      for (let mdl of mdls) {
        const type = mdl.rawModule.type;
        if (
          type === Type.FabricMod
        ) {
          if (!mdl.required.value) {
            mods[mdl.getVersionlessMavenIdentifier()] = scanOptionalSubModules(
              mdl.subModules,
              mdl,
            );
          } else {
            if (mdl.subModules.length > 0) {
              const v = scanOptionalSubModules(mdl.subModules, mdl);
              if (typeof v === "object") {
                mods[mdl.getVersionlessMavenIdentifier()] = v;
              }
            }
          }
        }
      }

      syncedCfgs.push({
        id,
        mods,
      });
    }
  }

  ConfigManager.setModConfigurations(syncedCfgs);
  ConfigManager.save();
}

/**
 * Ensure java configurations are present for the available servers.
 *
 * @param {Object} data The distro index object.
 */
function ensureJavaSettings(data) {
  // Nothing too fancy for now.
  for (const serv of data.servers) {
    ConfigManager.ensureJavaConfig(
      serv.rawServer.id,
      serv.effectiveJavaOptions,
      serv.rawServer.javaOptions?.ram,
    );
  }

  ConfigManager.save();
}

/**
 * Recursively scan for optional sub modules. If none are found,
 * this function returns a boolean. If optional sub modules do exist,
 * a recursive configuration object is returned.
 *
 * @returns {boolean | Object} The resolved mod configuration.
 */
function scanOptionalSubModules(mdls, origin) {
  if (mdls != null) {
    const mods = {};

    for (let mdl of mdls) {
      const type = mdl.rawModule.type;
      // Optional types.
      if (
        type === Type.FabricMod
      ) {
        // It is optional.
        if (!mdl.required.value) {
          mods[mdl.getVersionlessMavenIdentifier()] = scanOptionalSubModules(
            mdl.subModules,
            mdl,
          );
        } else {
          if (mdl.subModules.length > 0) {
            const v = scanOptionalSubModules(mdl.subModules, mdl);
            if (typeof v === "object") {
              mods[mdl.getVersionlessMavenIdentifier()] = v;
            }
          }
        }
      }
    }

    if (Object.keys(mods).length > 0) {
      const ret = {
        mods,
      };
      if (!origin.required.value) {
        ret.value = origin.required.def;
      }
      return ret;
    }
  }
  return origin.required.def;
}

/**
 * Recursively merge an old configuration into a new configuration.
 *
 * @param {boolean | Object} o The old configuration value.
 * @param {boolean | Object} n The new configuration value.
 * @param {boolean} nReq If the new value is a required mod.
 *
 * @returns {boolean | Object} The merged configuration.
 */
function mergeModConfiguration(o, n, nReq = false) {
  if (typeof o === "boolean") {
    if (typeof n === "boolean") return o;
    else if (typeof n === "object") {
      if (!nReq) {
        n.value = o;
      }
      return n;
    }
  } else if (typeof o === "object") {
    if (typeof n === "boolean")
      return typeof o.value !== "undefined" ? o.value : true;
    else if (typeof n === "object") {
      if (!nReq) {
        n.value = typeof o.value !== "undefined" ? o.value : true;
      }

      const newMods = Object.keys(n.mods);
      for (let i = 0; i < newMods.length; i++) {
        const mod = newMods[i];
        if (o.mods[mod] != null) {
          n.mods[mod] = mergeModConfiguration(o.mods[mod], n.mods[mod]);
        }
      }

      return n;
    }
  }
  // If for some reason we haven't been able to merge,
  // wipe the old value and use the new one. Just to be safe
  return n;
}

async function validateSelectedAccount() {
  const selectedAcc = ConfigManager.getSelectedAccount();
  if (selectedAcc != null) {
    const val = await AuthManager.validateSelected();
    if (!val) {
      ConfigManager.removeAuthAccount(selectedAcc.uuid);
      ConfigManager.save();
      const accLen = Object.keys(ConfigManager.getAuthAccounts()).length;
      setOverlayContent(
        Lang.queryJS("uibinder.validateAccount.failedMessageTitle"),
        accLen > 0
          ? Lang.queryJS("uibinder.validateAccount.failedMessage", {
            account: selectedAcc.displayName,
          })
          : Lang.queryJS(
            "uibinder.validateAccount.failedMessageSelectAnotherAccount",
            { account: selectedAcc.displayName },
          ),
        Lang.queryJS("uibinder.validateAccount.loginButton"),
        Lang.queryJS("uibinder.validateAccount.selectAnotherAccountButton"),
      );
      setOverlayHandler(() => {
        loginOptionsViewOnLoginSuccess = getCurrentView();
        loginOptionsViewOnLoginCancel = VIEWS.loginOptions;

        if (accLen > 0) {
          loginOptionsViewOnCancel = getCurrentView();
          loginOptionsViewCancelHandler = () => {
            ConfigManager.addMicrosoftAuthAccount(
              selectedAcc.uuid,
              selectedAcc.accessToken,
              selectedAcc.username,
              selectedAcc.expiresAt,
              selectedAcc.microsoft.access_token,
              selectedAcc.microsoft.refresh_token,
              selectedAcc.microsoft.expires_at,
            );
            ConfigManager.save();
            validateSelectedAccount();
          };
          loginOptionsCancelEnabled(true);
        } else {
          loginOptionsCancelEnabled(false);
        }
        toggleOverlay(false);
        switchView(getCurrentView(), VIEWS.loginOptions);
      });
      setDismissHandler(async () => {
        if (accLen > 1) {
          await prepareAccountSelectionList();
          $("#overlayContent").fadeOut(250, () => {
            bindOverlayKeys(true, "accountSelectContent", true);
            $("#accountSelectContent").fadeIn(250);
          });
        } else {
          const accountsObj = ConfigManager.getAuthAccounts();
          const accounts = Array.from(
            Object.keys(accountsObj),
            (v) => accountsObj[v],
          );
          // This function validates the account switch.
          setSelectedAccount(accounts[0].uuid);
          toggleOverlay(false);
        }
      });
      toggleOverlay(true, accLen > 0);
    } else {
      return true;
    }
  } else {
    return true;
  }
}

/**
 * Temporary function to update the selected account along
 * with the relevent UI elements.
 *
 * @param {string} uuid The UUID of the account.
 */
function setSelectedAccount(uuid) {
  const authAcc = ConfigManager.setSelectedAccount(uuid);
  ConfigManager.save();
  updateSelectedAccount(authAcc);
  validateSelectedAccount();
}

// Synchronous Listener
document.addEventListener(
  "readystatechange",
  async () => {
    if (
      document.readyState === "interactive" ||
      document.readyState === "complete"
    ) {
      if (rscShouldLoad) {
        rscShouldLoad = false;
        if (!fatalStartupError) {
          const data = await DistroAPI.getDistribution();
          await showMainUI(data);
        } else {
          showFatalStartupError();
        }
      }
    }
  },
  false,
);

// Actions that must be performed after the distribution index is downloaded.
rl.distributionReady.then(async (res) => {
  if (res) {
    const data = await DistroAPI.getDistribution();
    syncModConfigurations(data);
    ensureJavaSettings(data);
    if (
      document.readyState === "interactive" ||
      document.readyState === "complete"
    ) {
      await showMainUI(data);
    } else {
      rscShouldLoad = true;
    }
  } else {
    fatalStartupError = true;
    if (
      document.readyState === "interactive" ||
      document.readyState === "complete"
    ) {
      showFatalStartupError();
    } else {
      rscShouldLoad = true;
    }
  }
});

