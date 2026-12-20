/**
 * Core UI functions are initialized in this file. This prevents
 * unexpected errors from breaking the core features. Specifically,
 * actions in this file should not require the usage of any internal
 * modules, excluding dependencies.
 */
// Requirements
const $ = rl.jquery;
const { isDev, shell } = rl;
const Lang = rl.lang;

const loggerUICore = rl.getLogger("UICore");
const loggerAutoUpdater = rl.getLogger("AutoUpdater");

function copy(value) {
  navigator.clipboard.writeText(value);
}

// Disable eval function.
window.eval = function () {
  throw new Error("Sorry, this app does not support window.eval().");
};

// Initialize auto updates in production environments.
let updateCheckListener;
let updateReady = false;

const skippedUpdate = () => localStorage.getItem("rl.updateSkipped");
function showUpdateBanner(text, installable = false, version = null) {
  document.getElementById("updateBanner").style.display = "flex";
  document.getElementById("updateBannerText").textContent = text;
  const btn = document.getElementById("updateBannerButton");
  btn.style.display = installable ? "" : "none";
  btn.textContent = Lang.queryJS("landing.update.installNow");
  btn.onclick = () => rl.updater.action("installUpdateNow");
  const skip = document.getElementById("updateBannerSkip");
  skip.style.display = installable ? "" : "none";
  skip.textContent = Lang.queryJS("landing.update.skip");
  skip.onclick = () => {
    localStorage.setItem("rl.updateSkipped", version);
    rl.updater.skip();
    document.getElementById("updateBanner").style.display = "none";
  };
}
if (!isDev) {
  rl.updater.onNotification((arg, info) => {
    switch (arg) {
      case "checking-for-update":
        loggerAutoUpdater.info("Checking for update..");
        settingsUpdateButtonStatus(
          Lang.queryJS("uicore.autoUpdate.checkingForUpdateButton"),
          true,
        );
        break;
      case "update-available":
        loggerAutoUpdater.info("New update available", info.version);

        if (rl.platform === "darwin") {
          info.darwindownload = `https://github.com/Redllamaaa/RedLauncher/releases/download/v${info.version}/RedLauncher-setup-${info.version}${rl.arch === "arm64" ? "-arm64" : "-x64"}.dmg`;
          showUpdateUI(info);
        }

        populateSettingsUpdateInformation(info);
        if (skippedUpdate() === info.version) break; // no banner; it still downloads for Settings > Install
        showUpdateBanner(Lang.queryJS("landing.update.downloading", { version: info.version }));
        rl.updater.onProgress((got, total) => {
          if (updateReady || !total) return;
          showUpdateBanner(Lang.queryJS("landing.update.downloadingPct", { version: info.version, percent: String(Math.floor((got / total) * 100)) }));
        });
        break;
      case "update-downloaded":
        updateReady = true;
        if (skippedUpdate() === info.version) rl.updater.skip();
        else showUpdateBanner(Lang.queryJS("landing.update.ready", { version: info.version }), true, info.version);
        loggerAutoUpdater.info(
          "Update " + info.version + " ready to be installed.",
        );
        settingsUpdateButtonStatus(
          Lang.queryJS("uicore.autoUpdate.installNowButton"),
          false,
          () => {
            if (!isDev) {
              rl.updater.action("installUpdateNow");
            }
          },
        );
        showUpdateUI(info);
        break;
      case "update-not-available":
        loggerAutoUpdater.info("No new update found.");
        settingsUpdateButtonStatus(
          Lang.queryJS("uicore.autoUpdate.checkForUpdatesButton"),
        );
        break;
      case "ready":
        updateCheckListener = setInterval(() => {
          if (!updateReady) rl.updater.action("checkForUpdate");
        }, 1800000);
        rl.updater.action("checkForUpdate");
        break;
      case "realerror":
        if (info != null && info.code != null) {
          if (info.code === "ERR_UPDATER_INVALID_RELEASE_FEED") {
            loggerAutoUpdater.info("No suitable releases found.");
          } else if (info.code === "ERR_XML_MISSED_ELEMENT") {
            loggerAutoUpdater.info("No releases found.");
          } else {
            loggerAutoUpdater.error("Error during update check..", info);
            loggerAutoUpdater.debug("Error Code:", info.code);
          }
        }
        break;
      default:
        loggerAutoUpdater.info("Unknown argument", arg);
        break;
    }
  });
}

function showUpdateUI(info) {
  const seal = document.getElementById("image_seal_container");
  seal.setAttribute("update", true);
  document.getElementById("updateAvailableTooltip").textContent = Lang.queryJS(
    "landing.update.tooltip",
    { version: info.version },
  );
  seal.onclick = () => {
    switchView(getCurrentView(), VIEWS.settings, 500, 500, () => {
      settingsNavItemListener(
        document.getElementById("settingsNavUpdate"),
        false,
      );
    });
  };
}

/* jQuery Example
$(function(){
    loggerUICore.info('UICore Initialized');
})*/

document.addEventListener(
  "readystatechange",
  function () {
    if (document.readyState === "interactive") {
      loggerUICore.info("UICore Initializing..");

      // Remove focus from social media buttons once they're clicked.
      Array.from(document.getElementsByClassName("mediaURL")).map((val) => {
        val.addEventListener("click", (e) => {
          document.activeElement.blur();
        });
      });
    } else if (document.readyState === "complete") {
      //266.01
      //170.8
      //53.21
      // Bind progress bar length to length of bot wrapper
      //const targetWidth = document.getElementById("launch_content").getBoundingClientRect().width
      //const targetWidth2 = document.getElementById("server_selection").getBoundingClientRect().width
      //const targetWidth3 = document.getElementById("launch_button").getBoundingClientRect().width

      document.getElementById("launch_details").style.maxWidth = 266.01;
      document.getElementById("launch_progress").style.width = 170.8;
      document.getElementById("launch_details_right").style.maxWidth = 170.8;
      document.getElementById("launch_progress_label").style.width = 53.21;
    }
  },
  false,
);

/**
 * Open web links in the user's default browser.
 */
$(document).on("click", "a[href^=\"http\"]", function (event) {
  event.preventDefault();
  shell.openExternal(this.href);
});

/**
 * Opens DevTools window if you hold (ctrl + shift + i).
 * This will crash the program if you are using multiple
 * DevTools, for example the chrome debugger in VS Code.
 */
document.addEventListener("keydown", function (e) {
  if ((e.key === "I" || e.key === "i") && e.ctrlKey && e.shiftKey) {
    let window = rl.window;
    window.toggleDevTools();
  }
});
