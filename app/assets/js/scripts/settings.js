// Requirements
const { os } = rl;

const DropinModUtil = rl.dropin;
const { MSFT_REPLY_TYPE, MSFT_ERROR } = rl.msft;

const settingsState = {
  invalid: new Set(),
};

function bindSettingsSelect() {
  for (let ele of document.getElementsByClassName("settingsSelectContainer")) {
    const selectedDiv = ele.getElementsByClassName("settingsSelectSelected")[0];

    selectedDiv.onclick = (e) => {
      e.stopPropagation();
      closeSettingsSelect(e.target);
      e.target.nextElementSibling.toggleAttribute("hidden");
      e.target.classList.toggle("select-arrow-active");
    };
  }
}

function closeSettingsSelect(el) {
  for (let ele of document.getElementsByClassName("settingsSelectContainer")) {
    const selectedDiv = ele.getElementsByClassName("settingsSelectSelected")[0];
    const optionsDiv = ele.getElementsByClassName("settingsSelectOptions")[0];

    if (!(selectedDiv === el)) {
      selectedDiv.classList.remove("select-arrow-active");
      optionsDiv.setAttribute("hidden", "");
    }
  }
}

/* If the user clicks anywhere outside the select box,
then close all select boxes: */
document.addEventListener("click", closeSettingsSelect);

bindSettingsSelect();

function bindFileSelectors() {
  for (let ele of document.getElementsByClassName("settingsFileSelButton")) {
    ele.onclick = async (e) => {
      const isJavaExecSel = ele.id === "settingsJavaExecSel";
      const directoryDialog =
        ele.hasAttribute("dialogDirectory") &&
        ele.getAttribute("dialogDirectory") == "true";
      const properties = directoryDialog
        ? ["openDirectory", "createDirectory"]
        : ["openFile"];

      const options = {
        properties,
      };

      if (ele.hasAttribute("dialogTitle")) {
        options.title = ele.getAttribute("dialogTitle");
      }

      if (isJavaExecSel && rl.platform === "win32") {
        options.filters = [
          {
            name: Lang.queryJS("settings.fileSelectors.executables"),
            extensions: ["exe"],
          },
          {
            name: Lang.queryJS("settings.fileSelectors.allFiles"),
            extensions: ["*"],
          },
        ];
      }

      const res = await rl.dialog.showOpenDialog(options);
      if (!res.canceled) {
        ele.previousElementSibling.value = res.filePaths[0];
        if (isJavaExecSel) {
          await populateJavaExecDetails(ele.previousElementSibling.value);
        }
      }
    };
  }
}

bindFileSelectors();

/**
 * General Settings Functions
 */

/**
 * Bind value validators to the settings UI elements. These will
 * validate against the criteria defined in the ConfigManager (if
 * any). If the value is invalid, the UI will reflect this and saving
 * will be disabled until the value is corrected. This is an automated
 * process. More complex UI may need to be bound separately.
 */

closeOnLaunchCheckbox = document.querySelector("input[cValue=\"CloseOnLaunch\"]");
launchDetachedCheckbox = document.querySelector(
  "input[cValue=\"LaunchDetached\"]",
);

closeOnLaunchCheckbox.addEventListener("change", function () {
  if (this.checked) {
    launchDetachedCheckbox.disabled = true;
    launchDetachedCheckbox.checked = true;
  } else {
    launchDetachedCheckbox.disabled = false;
  }
});

function initSettingsValidators() {
  const sEls = document
    .getElementById("settingsContainer")
    .querySelectorAll("[cValue]");
  Array.from(sEls).map((v, index, arr) => {
    const vFn = ConfigManager["validate" + v.getAttribute("cValue")];
    if (typeof vFn === "function") {
      if (v.tagName === "INPUT") {
        if (v.type === "number" || v.type === "text") {
          v.addEventListener("keyup", (e) => {
            const v = e.target;
            if (!vFn(v.value)) {
              settingsState.invalid.add(v.id);
              v.setAttribute("error", "");
              settingsSaveDisabled(true);
            } else {
              if (v.hasAttribute("error")) {
                v.removeAttribute("error");
                settingsState.invalid.delete(v.id);
                if (settingsState.invalid.size === 0) {
                  settingsSaveDisabled(false);
                }
              }
            }
          });
        }
      }
    }
  });
}

/**
 * Load configuration values onto the UI. This is an automated process.
 */
async function initSettingsValues() {
  const sEls = document
    .getElementById("settingsContainer")
    .querySelectorAll("[cValue]");

  for (const v of sEls) {
    const cVal = v.getAttribute("cValue");
    const serverDependent = v.hasAttribute("serverDependent"); // Means the first argument is the server id.
    const gFn = ConfigManager["get" + cVal];
    const gFnOpts = [];
    if (serverDependent) {
      gFnOpts.push(ConfigManager.getSelectedServer());
    }
    if (typeof gFn === "function") {
      if (v.tagName === "INPUT") {
        if (v.type === "number" || v.type === "text") {
          // Special Conditions
          if (cVal === "JavaExecutable") {
            v.value = gFn.apply(null, gFnOpts);
            await populateJavaExecDetails(v.value);
          } else if (cVal === "DataDirectory") {
            v.value = gFn.apply(null, gFnOpts);
          } else if (cVal === "JVMOptions") {
            v.value = gFn.apply(null, gFnOpts).join(" ");
          } else {
            v.value = gFn.apply(null, gFnOpts);
          }
        } else if (v.type === "checkbox") {
          v.checked = gFn.apply(null, gFnOpts);
        }
      } else if (v.tagName === "DIV") {
        if (v.classList.contains("rangeSlider")) {
          // Special Conditions
          if (cVal === "MinRAM" || cVal === "MaxRAM") {
            let val = gFn.apply(null, gFnOpts);
            if (val.endsWith("M")) {
              val = Number(val.substring(0, val.length - 1)) / 1024;
            } else {
              val = Number.parseFloat(val);
            }

            v.setAttribute("value", val);
          } else {
            v.setAttribute(
              "value",
              Number.parseFloat(gFn.apply(null, gFnOpts)),
            );
          }
        }
      }
    }
  }
}

/**
 * Save the settings values.
 */
function saveSettingsValues() {
  const sEls = document
    .getElementById("settingsContainer")
    .querySelectorAll("[cValue]");
  Array.from(sEls).map((v, index, arr) => {
    const cVal = v.getAttribute("cValue");
    const serverDependent = v.hasAttribute("serverDependent"); // Means the first argument is the server id.
    const sFn = ConfigManager["set" + cVal];
    const sFnOpts = [];
    if (serverDependent) {
      sFnOpts.push(ConfigManager.getSelectedServer());
    }
    if (typeof sFn === "function") {
      if (v.tagName === "INPUT") {
        if (v.type === "number" || v.type === "text") {
          // Special Conditions
          if (cVal === "JVMOptions") {
            if (!v.value.trim()) {
              sFnOpts.push([]);
              sFn.apply(null, sFnOpts);
            } else {
              sFnOpts.push(v.value.trim().split(/\s+/));
              sFn.apply(null, sFnOpts);
            }
          } else {
            sFnOpts.push(v.value);
            sFn.apply(null, sFnOpts);
          }
        } else if (v.type === "checkbox") {
          sFnOpts.push(v.checked);
          sFn.apply(null, sFnOpts);
        }
      } else if (v.tagName === "DIV") {
        if (v.classList.contains("rangeSlider")) {
          // Special Conditions
          if (cVal === "MinRAM" || cVal === "MaxRAM") {
            let val = Number(v.getAttribute("value"));
            if (val % 1 > 0) {
              val = val * 1024 + "M";
            } else {
              val = val + "G";
            }

            sFnOpts.push(val);
            sFn.apply(null, sFnOpts);
          } else {
            sFnOpts.push(v.getAttribute("value"));
            sFn.apply(null, sFnOpts);
          }
        }
      }
    }
  });
}

let selectedSettingsTab = "settingsTabAccount";

/**
 * Modify the settings container UI when the scroll threshold reaches
 * a certain poin.
 *
 * @param {UIEvent} e The scroll event.
 */
function settingsTabScrollListener(e) {
  if (
    e.target.scrollTop >
    Number.parseFloat(getComputedStyle(e.target.firstElementChild).marginTop)
  ) {
    document.getElementById("settingsContainer").setAttribute("scrolled", "");
  } else {
    document.getElementById("settingsContainer").removeAttribute("scrolled");
  }
}

/**
 * Bind functionality for the settings navigation items.
 */
function setupSettingsTabs() {
  Array.from(document.getElementsByClassName("settingsNavItem")).map((val) => {
    if (val.hasAttribute("rSc")) {
      val.onclick = () => {
        settingsNavItemListener(val);
      };
    }
  });
}

/**
 * Settings nav item onclick lisener. Function is exposed so that
 * other UI elements can quickly toggle to a certain tab from other views.
 *
 * @param {Element} ele The nav item which has been clicked.
 * @param {boolean} fade Optional. True to fade transition.
 */
function settingsNavItemListener(ele, fade = true) {
  if (ele.hasAttribute("selected")) {
    return;
  }
  const navItems = document.getElementsByClassName("settingsNavItem");
  for (let i = 0; i < navItems.length; i++) {
    if (navItems[i].hasAttribute("selected")) {
      navItems[i].removeAttribute("selected");
    }
  }
  ele.setAttribute("selected", "");
  let prevTab = selectedSettingsTab;
  selectedSettingsTab = ele.getAttribute("rSc");

  document.getElementById(prevTab).onscroll = null;
  document.getElementById(selectedSettingsTab).onscroll =
    settingsTabScrollListener;

  if (fade) {
    $(`#${prevTab}`).fadeOut(250, () => {
      $(`#${selectedSettingsTab}`).fadeIn({
        duration: 250,
        start: () => {
          settingsTabScrollListener({
            target: document.getElementById(selectedSettingsTab),
          });
        },
      });
    });
  } else {
    $(`#${prevTab}`).hide(0, () => {
      $(`#${selectedSettingsTab}`).show({
        duration: 0,
        start: () => {
          settingsTabScrollListener({
            target: document.getElementById(selectedSettingsTab),
          });
        },
      });
    });
  }
}

const settingsNavDone = document.getElementById("settingsNavDone");

/**
 * Set if the settings save (done) button is disabled.
 *
 * @param {boolean} v True to disable, false to enable.
 */
function settingsSaveDisabled(v) {
  settingsNavDone.disabled = v;
}

function fullSettingsSave() {
  saveSettingsValues();
  saveModConfiguration();
  ConfigManager.save();
  saveDropinModConfiguration();
  saveShaderpackSettings();
}

/* Closes the settings view and saves all data. */
settingsNavDone.onclick = () => {
  fullSettingsSave();
  switchView(getCurrentView(), VIEWS.landing);
};

/**
 * Account Management Tab
 */

const msftLoginLogger = rl.getLogger("Microsoft Login");
const msftLogoutLogger = rl.getLogger("Microsoft Logout");

// Bind the add microsoft account button.
document.getElementById("settingsAddMicrosoftAccount").onclick = (e) => {
  switchView(getCurrentView(), VIEWS.waiting, 500, 500, () => {
    rl.msft.login(VIEWS.settings, VIEWS.settings);
  });
};

// Bind reply for Microsoft Login.
rl.msft.onLogin((...arguments_) => {
  if (arguments_[0] === MSFT_REPLY_TYPE.ERROR) {
    const viewOnClose = arguments_[2];
    console.log(arguments_);
    switchView(getCurrentView(), viewOnClose, 500, 500, () => {
      if (arguments_[1] === MSFT_ERROR.NOT_FINISHED) {
        // User cancelled.
        msftLoginLogger.info("Login cancelled by user.");
        return;
      }

      // Unexpected error.
      setOverlayContent(
        Lang.queryJS("settings.msftLogin.errorTitle"),
        Lang.queryJS("settings.msftLogin.errorMessage"),
        Lang.queryJS("settings.msftLogin.okButton"),
      );
      setOverlayHandler(() => {
        toggleOverlay(false);
      });
      toggleOverlay(true);
    });
  } else if (arguments_[0] === MSFT_REPLY_TYPE.SUCCESS) {
    const queryMap = arguments_[1];
    const viewOnClose = arguments_[2];

    // Error from request to Microsoft.
    if (Object.prototype.hasOwnProperty.call(queryMap, "error")) {
      switchView(getCurrentView(), viewOnClose, 500, 500, () => {
        // TODO Dont know what these errors are. Just show them I guess.
        // This is probably if you messed up the app registration with Azure.
        let error = queryMap.error; // Error might be 'access_denied' ?
        let errorDesc = queryMap.error_description;
        console.log(
          "Error getting authCode, is Azure application registered correctly?",
        );
        console.log(error);
        console.log(errorDesc);
        console.log("Full query map: ", queryMap);
        setOverlayContent(
          error,
          errorDesc,
          Lang.queryJS("settings.msftLogin.okButton"),
        );
        setOverlayHandler(() => {
          toggleOverlay(false);
        });
        toggleOverlay(true);
      });
    } else {
      msftLoginLogger.info(
        "Acquired authCode, proceeding with authentication.",
      );

      const authCode = queryMap.code;
      AuthManager.addMicrosoftAccount(authCode)
        .then((value) => {
          updateSelectedAccount(value);
          switchView(getCurrentView(), viewOnClose, 500, 500, async () => {
            await prepareSettings();
          });
        })
        .catch((displayableError) => {
          let actualDisplayableError;
          if (isDisplayableError(displayableError)) {
            msftLoginLogger.error("Error while logging in.", displayableError);
            actualDisplayableError = displayableError;
          } else {
            // Uh oh.
            msftLoginLogger.error(
              "Unhandled error during login.",
              displayableError,
            );
            actualDisplayableError = Lang.queryJS("login.error.unknown");
          }

          switchView(getCurrentView(), viewOnClose, 500, 500, () => {
            setOverlayContent(
              actualDisplayableError.title,
              actualDisplayableError.desc,
              Lang.queryJS("login.tryAgain"),
            );
            setOverlayHandler(() => {
              toggleOverlay(false);
            });
            toggleOverlay(true);
          });
        });
    }
  }
});

/**
 * Bind functionality for the account selection buttons. If another account
 * is selected, the UI of the previously selected account will be updated.
 */
function bindAuthAccountSelect() {
  Array.from(document.getElementsByClassName("settingsAuthAccountSelect")).map(
    (val) => {
      val.onclick = (e) => {
        if (val.hasAttribute("selected")) {
          return;
        }
        const selectBtns = document.getElementsByClassName(
          "settingsAuthAccountSelect",
        );
        for (let i = 0; i < selectBtns.length; i++) {
          if (selectBtns[i].hasAttribute("selected")) {
            selectBtns[i].removeAttribute("selected");
            selectBtns[i].innerHTML = Lang.queryJS(
              "settings.authAccountSelect.selectButton",
            );
          }
        }
        val.setAttribute("selected", "");
        val.innerHTML = Lang.queryJS(
          "settings.authAccountSelect.selectedButton",
        );
        setSelectedAccount(
          val.closest(".settingsAuthAccount").getAttribute("uuid"),
        );
      };
    },
  );
}

/**
 * Bind functionality for the log out button. If the logged out account was
 * the selected account, another account will be selected and the UI will
 * be updated accordingly.
 */
function bindAuthAccountLogOut() {
  Array.from(document.getElementsByClassName("settingsAuthAccountLogOut")).map(
    (val) => {
      val.onclick = (e) => {
        let isLastAccount = false;
        if (Object.keys(ConfigManager.getAuthAccounts()).length === 1) {
          isLastAccount = true;
          setOverlayContent(
            Lang.queryJS("settings.authAccountLogout.lastAccountWarningTitle"),
            Lang.queryJS(
              "settings.authAccountLogout.lastAccountWarningMessage",
            ),
            Lang.queryJS("settings.authAccountLogout.confirmButton"),
            Lang.queryJS("settings.authAccountLogout.cancelButton"),
          );
          setOverlayHandler(() => {
            processLogOut(val, isLastAccount);
            toggleOverlay(false);
          });
          setDismissHandler(() => {
            toggleOverlay(false);
          });
          toggleOverlay(true, true);
        } else {
          processLogOut(val, isLastAccount);
        }
      };
    },
  );
}

let msAccDomElementCache;
/**
 * Process a log out.
 *
 * @param {Element} val The log out button element.
 * @param {boolean} isLastAccount If this logout is on the last added account.
 */
function processLogOut(val, isLastAccount) {
  const parent = val.closest(".settingsAuthAccount");
  const uuid = parent.getAttribute("uuid");
  msAccDomElementCache = parent;
  switchView(getCurrentView(), VIEWS.waiting, 500, 500, () => {
    rl.msft.logout(uuid, isLastAccount);
  });
}

// Bind reply for Microsoft Logout.
rl.msft.onLogout((...arguments_) => {
  if (arguments_[0] === MSFT_REPLY_TYPE.ERROR) {
    switchView(getCurrentView(), VIEWS.settings, 500, 500, () => {
      if (arguments_.length > 1 && arguments_[1] === MSFT_ERROR.NOT_FINISHED) {
        // User cancelled.
        msftLogoutLogger.info("Logout cancelled by user.");
        return;
      }

      // Unexpected error.
      setOverlayContent(
        Lang.queryJS("settings.msftLogout.errorTitle"),
        Lang.queryJS("settings.msftLogout.errorMessage"),
        Lang.queryJS("settings.msftLogout.okButton"),
      );
      setOverlayHandler(() => {
        toggleOverlay(false);
      });
      toggleOverlay(true);
    });
  } else if (arguments_[0] === MSFT_REPLY_TYPE.SUCCESS) {
    const uuid = arguments_[1];
    const isLastAccount = arguments_[2];
    const prevSelAcc = ConfigManager.getSelectedAccount();

    msftLogoutLogger.info("Logout Successful. uuid:", uuid);

    AuthManager.removeMicrosoftAccount(uuid)
      .then(() => {
        if (!isLastAccount && uuid === prevSelAcc.uuid) {
          const selAcc = ConfigManager.getSelectedAccount();
          refreshAuthAccountSelected(selAcc.uuid);
          updateSelectedAccount(selAcc);
          validateSelectedAccount();
        }
        if (isLastAccount) {
          loginOptionsCancelEnabled(false);
          loginOptionsViewOnLoginSuccess = VIEWS.settings;
          loginOptionsViewOnLoginCancel = VIEWS.loginOptions;
          switchView(getCurrentView(), VIEWS.loginOptions);
        }
        if (msAccDomElementCache) {
          msAccDomElementCache.remove();
          msAccDomElementCache = null;
        }
      })
      .finally(() => {
        if (!isLastAccount) {
          switchView(getCurrentView(), VIEWS.settings, 500, 500);
        }
      });
  }
});

/**
 * Refreshes the status of the selected account on the auth account
 * elements.
 *
 * @param {string} uuid The UUID of the new selected account.
 */
function refreshAuthAccountSelected(uuid) {
  Array.from(document.getElementsByClassName("settingsAuthAccount")).map(
    (val) => {
      const selBtn = val.getElementsByClassName("settingsAuthAccountSelect")[0];
      if (uuid === val.getAttribute("uuid")) {
        selBtn.setAttribute("selected", "");
        selBtn.innerHTML = Lang.queryJS(
          "settings.authAccountSelect.selectedButton",
        );
      } else {
        if (selBtn.hasAttribute("selected")) {
          selBtn.removeAttribute("selected");
        }
        selBtn.innerHTML = Lang.queryJS(
          "settings.authAccountSelect.selectButton",
        );
      }
    },
  );
}

const settingsCurrentMicrosoftAccounts = document.getElementById(
  "settingsCurrentMicrosoftAccounts",
);

/**
 * Add auth account elements for each one stored in the authentication database.
 */
function populateAuthAccounts() {
  const authAccounts = ConfigManager.getAuthAccounts();
  const authKeys = Object.keys(authAccounts);
  if (authKeys.length === 0) {
    return;
  }
  const selectedUUID = ConfigManager.getSelectedAccount().uuid;

  let microsoftAuthAccountStr = "";

  authKeys.forEach((val) => {
    const acc = authAccounts[val];

    const accHtml = `<div class="settingsAuthAccount" uuid="${acc.uuid}">
            <div class="settingsAuthAccountLeft">
                <img class="settingsAuthAccountImage" alt="${acc.displayName}" src="https://mc-heads.net/head/${acc.uuid}/60">
            </div>
            <div class="settingsAuthAccountRight">
                <div class="settingsAuthAccountDetails">
                    <div class="settingsAuthAccountDetailPane">
                        <div class="settingsAuthAccountDetailTitle">${Lang.queryJS("settings.authAccountPopulate.username")}</div>
                        <div class="settingsAuthAccountDetailValue">${acc.displayName}</div>
                    </div>
                    <div class="settingsAuthAccountDetailPane">
                        <div class="settingsAuthAccountDetailTitle">${Lang.queryJS("settings.authAccountPopulate.uuid")}</div>
                        <div class="settingsAuthAccountDetailValue">${acc.uuid}</div>
                    </div>
                </div>
                <div class="settingsAuthAccountActions">
                    <button class="settingsAuthAccountSelect" ${selectedUUID === acc.uuid ? "selected>" + Lang.queryJS("settings.authAccountPopulate.selectedAccount") : ">" + Lang.queryJS("settings.authAccountPopulate.selectAccount")}</button>
                    <div class="settingsAuthAccountWrapper">
                        <button class="settingsAuthAccountLogOut">${Lang.queryJS("settings.authAccountPopulate.logout")}</button>
                    </div>
                </div>
            </div>
        </div>`;

    if (acc.type === "microsoft") {
      microsoftAuthAccountStr += accHtml;
    }
  });

  settingsCurrentMicrosoftAccounts.innerHTML = microsoftAuthAccountStr;
}

/**
 * Prepare the accounts tab for display.
 */
function prepareAccountsTab() {
  populateAuthAccounts();
  bindAuthAccountSelect();
  bindAuthAccountLogOut();
}

/**
 * Minecraft Tab
 */

/**
 * Disable decimals, negative signs, and scientific notation.
 */
document
  .getElementById("settingsGameWidth")
  .addEventListener("keydown", (e) => {
    if (/^[-.eE]$/.test(e.key)) {
      e.preventDefault();
    }
  });
document
  .getElementById("settingsGameHeight")
  .addEventListener("keydown", (e) => {
    if (/^[-.eE]$/.test(e.key)) {
      e.preventDefault();
    }
  });

/**
 * Mods Tab
 */

const settingsModsContainer = document.getElementById("settingsModsContainer");

/**
 * Escape a string for use in HTML text and attribute values.
 */
const esc = (s) =>
  String(s).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

/**
 * Resolve and update the mods on the UI.
 */
async function resolveModsForUI() {
  const nodes = rl.mods.view(ConfigManager.getSelectedServer());
  document.getElementById("settingsReqModsContent").innerHTML = modsToHtml(
    nodes.filter((n) => n.required),
    false,
  );
  document.getElementById("settingsOptModsContent").innerHTML = modsToHtml(
    nodes.filter((n) => !n.required),
    false,
  );
}

/**
 * Build the mod UI elements from the tree resolved in Rust (`rl.mods.view`).
 *
 * @param {Object[]} nodes Mods of one level: id, name, version, required, enabled, subs.
 * @param {boolean} submodules Whether or not we are building submodules.
 */
function modsToHtml(nodes, submodules) {
  return nodes
    .map(
      (m) => `<div id="${esc(m.id)}" class="settingsBaseMod settings${submodules ? "Sub" : ""}Mod" ${m.enabled ? "enabled" : ""}>
                    <div class="settingsModContent">
                        <div class="settingsModMainWrapper">
                            <div class="settingsModStatus"></div>
                            <div class="settingsModDetails">
                                <span class="settingsModName">${esc(m.name)}</span>
                                <span class="settingsModMeta">
                                    <span class="settingsModVersion">v${esc(m.version)}</span>
                                    ${m.fps ? `<span class="settingsModBoost">${Lang.queryJS("settings.mods.boost")}</span>` : ""}
                                </span>
                            </div>
                        </div>
                        <label class="toggleSwitch" ${m.required ? "reqmod" : ""}>
                            <input type="checkbox" ${m.required ? "disabled" : `formod="${esc(m.id)}"`} ${m.fps ? "data-fps" : ""} ${m.enabled ? "checked" : ""}>
                            <span class="toggleSwitchSlider"></span>
                        </label>
                    </div>
                    ${
                      m.subs.length > 0
                        ? `<div class="settingsSubModContainer">
                        ${modsToHtml(m.subs, true)}
                    </div>`
                        : ""
                    }
                </div>`,
    )
    .join("");
}

/**
 * Bind functionality to mod config toggle switches. Switching the value
 * will also switch the status color on the left of the mod UI.
 */
function bindModsToggleSwitch() {
  const sEls = settingsModsContainer.querySelectorAll("[formod]");
  Array.from(sEls).map((v, index, arr) => {
    v.onchange = () => {
      if (!v.checked && v.hasAttribute("data-fps")) {
        // Optimization mods raise FPS: undo the click and ask first.
        v.checked = true;
        confirmDisableFpsMod(v);
      } else {
        applyModToggle(v);
      }
    };
  });
  updateModCounts();
  filterMods();
}

/**
 * Mirror a toggle's state onto its row (status colour) and the section count.
 */
function applyModToggle(v) {
  const row = document.getElementById(v.getAttribute("formod"));
  if (v.checked) {
    row.setAttribute("enabled", "");
  } else {
    row.removeAttribute("enabled");
  }
  updateModCounts();
}

/**
 * Ask before turning off a mod that improves FPS. Dismissing keeps it on.
 */
function confirmDisableFpsMod(v) {
  const name = document
    .getElementById(v.getAttribute("formod"))
    .querySelector(".settingsModName").textContent;
  setOverlayContent(
    Lang.queryJS("settings.mods.keepTitle"),
    Lang.queryJS("settings.mods.keepMessage", { name: esc(name) }),
    Lang.queryJS("settings.mods.turnOff"),
    Lang.queryJS("settings.mods.keepOn"),
  );
  setOverlayHandler(() => {
    v.checked = false;
    applyModToggle(v);
    toggleOverlay(false);
  });
  setDismissHandler(null);
  toggleOverlay(true, true);
}

/**
 * Show "enabled / total" in the optional and drop-in section headers.
 */
function updateModCounts() {
  for (const id of ["settingsOptModsContainer", "settingsDropinModsContainer"]) {
    const boxes = document.querySelectorAll(`#${id} [formod]`);
    document.querySelector(`#${id} .settingsModsCount`).textContent =
      Lang.queryJS("settings.mods.count", {
        enabled: Array.from(boxes).filter((b) => b.checked).length,
        total: boxes.length,
      });
  }
}

/**
 * Hide mods whose name does not match the search box. A mod stays visible
 * if one of its sub-mods matches. Sub-mods follow their parent in the DOM,
 * so walking in reverse settles children before parents.
 */
function filterMods() {
  const q = document.getElementById("settingsModsSearch").value.trim().toLowerCase();
  const mods = settingsModsContainer.querySelectorAll(".settingsBaseMod");
  for (const el of Array.from(mods).reverse()) {
    el.hidden =
      q !== "" &&
      !el.querySelector(".settingsModName").textContent.toLowerCase().includes(q) &&
      !el.querySelector(".settingsBaseMod:not([hidden])");
  }
}

document.getElementById("settingsModsSearch").oninput = filterMods;

// Optional / Required / Drop-ins & Shaders switch; CSS shows the matching sections.
settingsModsSwitch.onclick = (e) => {
  const tab = e.target.closest("[data-pane]");
  if (!tab) return;
  settingsModsContainer.setAttribute("pane", tab.dataset.pane);
  for (const t of settingsModsSwitch.children) {
    t.setAttribute("aria-selected", t === tab);
  }
};

// Enable all / Disable all: applies to the visible mods in that section.
settingsModsContainer.addEventListener("click", (e) => {
  const btn = e.target.closest("[data-bulk]");
  if (btn == null) {
    return;
  }
  const on = btn.dataset.bulk === "on";
  const section = btn.closest("#settingsOptModsContainer, #settingsDropinModsContainer");
  for (const box of section.querySelectorAll("[formod]")) {
    // "Disable all" leaves optimization mods on.
    if (!on && box.hasAttribute("data-fps")) {
      continue;
    }
    if (box.checked !== on && !box.closest(".settingsBaseMod").hidden) {
      box.checked = on;
      box.onchange();
    }
  }
});

/**
 * Save the mod configuration based on the UI values.
 */
function saveModConfiguration() {
  const toggles = {};
  for (const el of settingsModsContainer.querySelectorAll(
    "[formod]:not([dropin])",
  )) {
    toggles[el.getAttribute("formod")] = el.checked;
  }
  rl.mods.save(ConfigManager.getSelectedServer(), toggles);
}

// Drop-in mod elements.

let CACHE_SETTINGS_MODS_DIR;
let CACHE_DROPIN_MODS;

/**
 * Resolve any located drop-in mods for this server and
 * populate the results onto the UI.
 */
async function resolveDropinModsForUI() {
  const serv = (await DistroAPI.getDistribution()).getServerById(
    ConfigManager.getSelectedServer(),
  );
  CACHE_SETTINGS_MODS_DIR = path.join(
    ConfigManager.getInstanceDirectory(),
    "mods",
  );
  CACHE_DROPIN_MODS = DropinModUtil.scanForDropinMods(
    CACHE_SETTINGS_MODS_DIR,
    serv.rawServer.minecraftVersion,
  );

  let dropinMods = "";

  for (dropin of CACHE_DROPIN_MODS) {
    dropinMods += `<div id="${esc(dropin.fullName)}" class="settingsBaseMod settingsDropinMod" ${!dropin.disabled ? "enabled" : ""}>
                    <div class="settingsModContent">
                        <div class="settingsModMainWrapper">
                            <div class="settingsModStatus"></div>
                            <div class="settingsModDetails">
                                <span class="settingsModName">${esc(dropin.name)}</span>
                                <div class="settingsDropinRemoveWrapper">
                                    <button class="settingsDropinRemoveButton" remmod="${esc(dropin.fullName)}">${Lang.queryJS("settings.dropinMods.removeButton")}</button>
                                </div>
                            </div>
                        </div>
                        <label class="toggleSwitch">
                            <input type="checkbox" formod="${esc(dropin.fullName)}" dropin ${!dropin.disabled ? "checked" : ""}>
                            <span class="toggleSwitchSlider"></span>
                        </label>
                    </div>
                </div>`;
  }

  document.getElementById("settingsDropinModsContent").innerHTML = dropinMods;
}

/**
 * Bind the remove button for each loaded drop-in mod.
 */
function bindDropinModsRemoveButton() {
  const sEls = settingsModsContainer.querySelectorAll("[remmod]");
  Array.from(sEls).map((v, index, arr) => {
    v.onclick = async () => {
      const fullName = v.getAttribute("remmod");
      const res = await DropinModUtil.deleteDropinMod(
        CACHE_SETTINGS_MODS_DIR,
        fullName,
      );
      if (res) {
        document.getElementById(fullName).remove();
      } else {
        setOverlayContent(
          Lang.queryJS("settings.dropinMods.deleteFailedTitle", {
            fullName: esc(fullName),
          }),
          Lang.queryJS("settings.dropinMods.deleteFailedMessage"),
          Lang.queryJS("settings.dropinMods.okButton"),
        );
        setOverlayHandler(null);
        toggleOverlay(true);
      }
    };
  });
}

/**
 * Bind functionality to the file system button for the selected
 * server configuration.
 */
function bindDropinModFileSystemButton() {
  const fsBtn = document.getElementById("settingsDropinFileSystemButton");
  fsBtn.onclick = () => {
    DropinModUtil.validateDir(CACHE_SETTINGS_MODS_DIR);
    shell.openPath(CACHE_SETTINGS_MODS_DIR);
  };
  fsBtn.ondragenter = (e) => {
    e.dataTransfer.dropEffect = "move";
    fsBtn.setAttribute("drag", "");
    e.preventDefault();
  };
  fsBtn.ondragover = (e) => {
    e.preventDefault();
  };
  fsBtn.ondragleave = (e) => {
    fsBtn.removeAttribute("drag");
  };

  fsBtn.ondrop = async (e) => {
    fsBtn.removeAttribute("drag");
    e.preventDefault();

    DropinModUtil.addDropinMods(e.dataTransfer.files, CACHE_SETTINGS_MODS_DIR);
    await reloadDropinMods();
  };
}

/**
 * Save drop-in mod states. Enabling and disabling is just a matter
 * of adding/removing the .disabled extension.
 */
function saveDropinModConfiguration() {
  for (dropin of CACHE_DROPIN_MODS) {
    const dropinUI = document.getElementById(dropin.fullName);
    if (dropinUI != null) {
      const dropinUIEnabled = dropinUI.hasAttribute("enabled");
      if (
        DropinModUtil.isDropinModEnabled(dropin.fullName) != dropinUIEnabled
      ) {
        DropinModUtil.toggleDropinMod(
          CACHE_SETTINGS_MODS_DIR,
          dropin.fullName,
          dropinUIEnabled,
        ).catch((err) => {
          if (!isOverlayVisible()) {
            setOverlayContent(
              Lang.queryJS("settings.dropinMods.failedToggleTitle"),
              err.message,
              Lang.queryJS("settings.dropinMods.okButton"),
            );
            setOverlayHandler(null);
            toggleOverlay(true);
          }
        });
      }
    }
  }
}

// Refresh the drop-in mods / shaderpacks when F5 is pressed on their tab.
document.addEventListener("keydown", async (e) => {
  if (getCurrentView() !== VIEWS.settings || e.key !== "F5") return;
  if (selectedSettingsTab === "settingsTabMods") {
    await reloadDropinMods();
  } else if (selectedSettingsTab === "settingsTabPacks") {
    saveShaderpackSettings();
    await resolveShaderpacksForUI();
  }
});

async function reloadDropinMods() {
  await resolveDropinModsForUI();
  bindDropinModsRemoveButton();
  bindDropinModFileSystemButton();
  bindModsToggleSwitch();
  filterMods(); // the list was rebuilt: keep the active search
}

// Shaderpack

let CACHE_SETTINGS_INSTANCE_DIR;
let CACHE_SHADERPACKS;
let CACHE_SELECTED_SHADERPACK;

/**
 * Load shaderpack information.
 */
async function resolveShaderpacksForUI() {
  const serv = (await DistroAPI.getDistribution()).getServerById(
    ConfigManager.getSelectedServer(),
  );
  CACHE_SETTINGS_INSTANCE_DIR = ConfigManager.getInstanceDirectory();
  CACHE_SHADERPACKS = DropinModUtil.scanForShaderpacks(
    CACHE_SETTINGS_INSTANCE_DIR,
  );
  CACHE_SELECTED_SHADERPACK = DropinModUtil.getEnabledShaderpack(
    CACHE_SETTINGS_INSTANCE_DIR,
  );

  setShadersOptions(CACHE_SHADERPACKS, CACHE_SELECTED_SHADERPACK);
  resolveResourcepacksForUI();
}

function resolveResourcepacksForUI() {
  const packs = DropinModUtil.scanForResourcepacks(CACHE_SETTINGS_INSTANCE_DIR);
  document.getElementById("settingsResourcepackList").innerHTML = packs.length
    ? packs.map((p) => `<div class="settingsResourcepack">${esc(p.name)}</div>`).join("")
    : Lang.queryJS("settings.import.noResourcepacks");
  document.getElementById("settingsResourcepackButton").onclick = () => {
    const dir = path.join(CACHE_SETTINGS_INSTANCE_DIR, "resourcepacks");
    DropinModUtil.validateDir(dir);
    shell.openPath(dir);
  };
}

function setShadersOptions(arr, selected) {
  const cont = document.getElementById("settingsShadersOptions");
  cont.innerHTML = "";
  for (let opt of arr) {
    const d = document.createElement("DIV");
    d.innerHTML = opt.name;
    d.setAttribute("value", opt.fullName);
    if (opt.fullName === selected) {
      d.setAttribute("selected", "");
      document.getElementById("settingsShadersSelected").innerHTML = opt.name;
    }
    d.addEventListener("click", function (e) {
      this.parentNode.previousElementSibling.innerHTML = this.innerHTML;
      for (let sib of this.parentNode.children) {
        sib.removeAttribute("selected");
      }
      this.setAttribute("selected", "");
      closeSettingsSelect();
    });
    cont.appendChild(d);
  }
}

function saveShaderpackSettings() {
  let sel = "OFF";
  for (let opt of document.getElementById("settingsShadersOptions")
    .childNodes) {
    if (opt.hasAttribute("selected")) {
      sel = opt.getAttribute("value");
    }
  }
  DropinModUtil.setEnabledShaderpack(CACHE_SETTINGS_INSTANCE_DIR, sel);
}

function bindShaderpackButton() {
  const spBtn = document.getElementById("settingsShaderpackButton");
  spBtn.onclick = () => {
    const p = path.join(CACHE_SETTINGS_INSTANCE_DIR, "shaderpacks");
    DropinModUtil.validateDir(p);
    shell.openPath(p);
  };
  spBtn.ondragenter = (e) => {
    e.dataTransfer.dropEffect = "move";
    spBtn.setAttribute("drag", "");
    e.preventDefault();
  };
  spBtn.ondragover = (e) => {
    e.preventDefault();
  };
  spBtn.ondragleave = (e) => {
    spBtn.removeAttribute("drag");
  };

  spBtn.ondrop = async (e) => {
    spBtn.removeAttribute("drag");
    e.preventDefault();

    DropinModUtil.addShaderpacks(
      e.dataTransfer.files,
      CACHE_SETTINGS_INSTANCE_DIR,
    );
    saveShaderpackSettings();
    await resolveShaderpacksForUI();
  };
}

// One-off copy of resourcepacks / shaderpacks / saves from another instance folder.
async function runImport(kinds) {
  const res = await rl.dialog.showOpenDialog({
    properties: ["openDirectory"],
  });
  if (res.canceled) return;
  let title, msg;
  const ack = document.getElementById("overlayAcknowledge");
  setOverlayContent(
    Lang.queryJS("settings.import.working"),
    "<div class=\"importSpinner\"></div>" + Lang.queryJS("settings.import.workingDesc"),
    "",
  );
  setOverlayHandler(() => {});
  ack.style.display = "none";
  toggleOverlay(true);
  try {
    const r = await DropinModUtil.importFrom(res.filePaths[0], CACHE_SETTINGS_INSTANCE_DIR, kinds);
    title = Lang.queryJS("settings.import.title");
    msg = Lang.queryJS("settings.import.message", r);
    await resolveShaderpacksForUI();
  } catch (err) {
    title = Lang.queryJS("settings.import.failed");
    msg = esc(String(err));
  }
  ack.style.display = "";
  setOverlayContent(title, msg, Lang.queryJS("settings.dropinMods.okButton"));
  setOverlayHandler(null);
}
document.getElementById("settingsImportButton").onclick = () => runImport(["resourcepacks", "shaderpacks", "saves"]);
// Overwrites the instance's own copies, hence the separate button.
document.getElementById("settingsImportSettingsButton").onclick = () => runImport(["options.txt", "optionsshaders.txt", "servers.dat"]);

// Server status bar functions.

/**
 * Load the currently selected server information onto the mods tab.
 */
async function loadSelectedServerOnModsTab() {
  const serv = (await DistroAPI.getDistribution()).getServerById(
    ConfigManager.getSelectedServer(),
  );

  for (const el of document.getElementsByClassName("settingsSelServContent")) {
    el.innerHTML = `
            <img class="serverListingImg" src="${esc(serv.rawServer.icon)}"/>
            <div class="serverListingDetails">
                <span class="serverListingName">${esc(serv.rawServer.name)}</span>
                <span class="serverListingDescription">${esc(serv.rawServer.description)}</span>
                <div class="serverListingInfo">
                    <div class="serverListingVersion">${esc(serv.rawServer.minecraftVersion)}</div>
                    <div class="serverListingRevision">${esc(serv.rawServer.version)}</div>
                    ${
                      serv.rawServer.mainServer
                        ? `<div class="serverListingStarWrapper">
                        <svg id="Layer_1" viewBox="0 0 107.45 104.74" width="20px" height="20px">
                            <defs>
                                <style>.cls-1{fill:#fff;}.cls-2{fill:none;stroke:#fff;stroke-miterlimit:10;}</style>
                            </defs>
                            <path class="cls-1" d="M100.93,65.54C89,62,68.18,55.65,63.54,52.13c2.7-5.23,18.8-19.2,28-27.55C81.36,31.74,63.74,43.87,58.09,45.3c-2.41-5.37-3.61-26.52-4.37-39-.77,12.46-2,33.64-4.36,39-5.7-1.46-23.3-13.57-33.49-20.72,9.26,8.37,25.39,22.36,28,27.55C39.21,55.68,18.47,62,6.52,65.55c12.32-2,33.63-6.06,39.34-4.9-.16,5.87-8.41,26.16-13.11,37.69,6.1-10.89,16.52-30.16,21-33.9,4.5,3.79,14.93,23.09,21,34C70,86.84,61.73,66.48,61.59,60.65,67.36,59.49,88.64,63.52,100.93,65.54Z"/>
                            <circle class="cls-2" cx="53.73" cy="53.9" r="38"/>
                        </svg>
                        <span class="serverListingStarTooltip">${Lang.queryJS("settings.serverListing.mainServer")}</span>
                    </div>`
                        : ""
                    }
                </div>
            </div>
        `;
  }
}

// Bind functionality to the server switch button.
Array.from(
  document.getElementsByClassName("settingsSwitchServerButton"),
).forEach((el) => {
  el.addEventListener("click", async (e) => {
    e.target.blur();
    await toggleServerSelection(true);
  });
});

/**
 * Function to refresh the current tab whenever the selected
 * server is changed.
 */
function animateSettingsTabRefresh() {
  $(`#${selectedSettingsTab}`).fadeOut(500, async () => {
    await prepareSettings();
    $(`#${selectedSettingsTab}`).fadeIn(500);
  });
}

/**
 * Prepare the Mods tab for display.
 */
async function prepareModsTab(first) {
  await resolveModsForUI();
  await resolveDropinModsForUI();
  await resolveShaderpacksForUI();
  bindDropinModsRemoveButton();
  bindDropinModFileSystemButton();
  bindShaderpackButton();
  bindModsToggleSwitch();
  await loadSelectedServerOnModsTab();
}

/**
 * Java Tab
 */

// DOM Cache
const settingsMaxRAMRange = document.getElementById("settingsMaxRAMRange");
const settingsMinRAMRange = document.getElementById("settingsMinRAMRange");
const settingsMaxRAMLabel = document.getElementById("settingsMaxRAMLabel");
const settingsMinRAMLabel = document.getElementById("settingsMinRAMLabel");
const settingsMemoryTotal = document.getElementById("settingsMemoryTotal");
const settingsMemoryAvail = document.getElementById("settingsMemoryAvail");
const settingsMemoryHint = document.getElementById("settingsMemoryHint");
const settingsJavaExecDetails = document.getElementById(
  "settingsJavaExecDetails",
);
const settingsJavaReqDesc = document.getElementById("settingsJavaReqDesc");
const settingsJvmOptsLink = document.getElementById("settingsJvmOptsLink");

const GIB = 1073741824;
const RAM_BAR_COLORS = { ok: null, warn: "#e8e18b", bad: "#e86060" };

/**
 * How risky an allocation is for this machine: "bad" when it takes half or more of the
 * installed RAM, "warn" when it is more than what is free right now, otherwise "ok".
 *
 * @param {number} gb The allocation in gigabytes.
 */
function ramStatus(gb) {
  if (gb >= os.totalmem() / GIB / 2) return "bad";
  if (gb > os.freemem() / GIB) return "warn";
  return "ok";
}

/**
 * Say in words what the slider colors mean for the current maximum.
 *
 * @param {number} maxGb The selected maximum in gigabytes.
 */
function updateMemoryHint(maxGb) {
  const status = ramStatus(maxGb);
  settingsMemoryHint.dataset.status = status;
  settingsMemoryHint.textContent = Lang.queryJS(`settings.ram.${status}`, {
    total: (os.totalmem() / GIB).toFixed(0),
    free: (os.freemem() / GIB).toFixed(1),
  });
}

// Bind on change event for min memory container.
settingsMinRAMRange.onchange = (e) => {
  // Current range values
  const sMaxV = Number(settingsMaxRAMRange.getAttribute("value"));
  const sMinV = Number(settingsMinRAMRange.getAttribute("value"));

  // Get reference to range bar.
  const bar = e.target.getElementsByClassName("rangeSliderBar")[0];
  bar.style.background = RAM_BAR_COLORS[ramStatus(sMinV)];

  // Increase maximum memory if the minimum exceeds its value.
  if (sMaxV < sMinV) {
    const sliderMeta = calculateRangeSliderMeta(settingsMaxRAMRange);
    updateRangedSlider(
      settingsMaxRAMRange,
      sMinV,
      ((sMinV - sliderMeta.min) / sliderMeta.step) * sliderMeta.inc,
    );
    settingsMaxRAMLabel.innerHTML = sMinV.toFixed(1) + "G";
  }

  // Update label
  settingsMinRAMLabel.innerHTML = sMinV.toFixed(1) + "G";
  updateMemoryHint(Math.max(sMaxV, sMinV));
};

// Bind on change event for max memory container.
settingsMaxRAMRange.onchange = (e) => {
  // Current range values
  const sMaxV = Number(settingsMaxRAMRange.getAttribute("value"));
  const sMinV = Number(settingsMinRAMRange.getAttribute("value"));

  // Get reference to range bar.
  const bar = e.target.getElementsByClassName("rangeSliderBar")[0];
  bar.style.background = RAM_BAR_COLORS[ramStatus(sMaxV)];

  // Decrease the minimum memory if the maximum value is less.
  if (sMaxV < sMinV) {
    const sliderMeta = calculateRangeSliderMeta(settingsMaxRAMRange);
    updateRangedSlider(
      settingsMinRAMRange,
      sMaxV,
      ((sMaxV - sliderMeta.min) / sliderMeta.step) * sliderMeta.inc,
    );
    settingsMinRAMLabel.innerHTML = sMaxV.toFixed(1) + "G";
  }
  settingsMaxRAMLabel.innerHTML = sMaxV.toFixed(1) + "G";
  updateMemoryHint(sMaxV);
};

/**
 * Calculate common values for a ranged slider.
 *
 * @param {Element} v The range slider to calculate against.
 * @returns {Object} An object with meta values for the provided ranged slider.
 */
function calculateRangeSliderMeta(v) {
  const val = {
    max: Number(v.getAttribute("max")),
    min: Number(v.getAttribute("min")),
    step: Number(v.getAttribute("step")),
  };
  val.ticks = (val.max - val.min) / val.step;
  val.inc = 100 / val.ticks;
  return val;
}

/**
 * Binds functionality to the ranged sliders. They're more than
 * just divs now :').
 */
function bindRangeSlider() {
  Array.from(document.getElementsByClassName("rangeSlider")).map((v) => {
    // Reference the track (thumb).
    const track = v.getElementsByClassName("rangeSliderTrack")[0];

    // Set the initial slider value.
    const value = v.getAttribute("value");
    const sliderMeta = calculateRangeSliderMeta(v);

    updateRangedSlider(
      v,
      value,
      ((value - sliderMeta.min) / sliderMeta.step) * sliderMeta.inc,
    );

    // The magic happens when we click on the track.
    track.onmousedown = (e) => {
      // Stop moving the track on mouse up.
      document.onmouseup = (e) => {
        document.onmousemove = null;
        document.onmouseup = null;
      };

      // Move slider according to the mouse position.
      document.onmousemove = (e) => {
        // Distance from the beginning of the bar in pixels.
        const diff = e.pageX - v.offsetLeft - track.offsetWidth / 2;

        // Don't move the track off the bar.
        if (diff >= 0 && diff <= v.offsetWidth - track.offsetWidth / 2) {
          // Convert the difference to a percentage.
          const perc = (diff / v.offsetWidth) * 100;
          // Calculate the percentage of the closest notch.
          const notch =
            Number(perc / sliderMeta.inc).toFixed(0) * sliderMeta.inc;

          // If we're close to that notch, stick to it.
          if (Math.abs(perc - notch) < sliderMeta.inc / 2) {
            updateRangedSlider(
              v,
              sliderMeta.min + sliderMeta.step * (notch / sliderMeta.inc),
              notch,
            );
          }
        }
      };
    };
  });
}

/**
 * Update a ranged slider's value and position.
 *
 * @param {Element} element The ranged slider to update.
 * @param {string | number} value The new value for the ranged slider.
 * @param {number} notch The notch that the slider should now be at.
 */
function updateRangedSlider(element, value, notch) {
  const oldVal = element.getAttribute("value");
  const bar = element.getElementsByClassName("rangeSliderBar")[0];
  const track = element.getElementsByClassName("rangeSliderTrack")[0];

  element.setAttribute("value", value);

  if (notch < 0) {
    notch = 0;
  } else if (notch > 100) {
    notch = 100;
  }

  const event = new MouseEvent("change", {
    target: element,
    type: "change",
    bubbles: false,
    cancelable: true,
  });

  let cancelled = !element.dispatchEvent(event);

  if (!cancelled) {
    track.style.left = notch + "%";
    bar.style.width = notch + "%";
  } else {
    element.setAttribute("value", oldVal);
  }
}

/**
 * Display the total and available RAM.
 */
function populateMemoryStatus() {
  settingsMemoryTotal.innerHTML =
    Number((os.totalmem() - GIB) / GIB).toFixed(1) + "G";
  settingsMemoryAvail.innerHTML = Number(os.freemem() / GIB).toFixed(1) + "G";
}

/**
 * Validate the provided executable path and display the data on
 * the UI.
 *
 * @param {string} execPath The executable path to populate against.
 */
async function populateJavaExecDetails(execPath) {
  const server = (await DistroAPI.getDistribution()).getServerById(
    ConfigManager.getSelectedServer(),
  );

  const details = await validateSelectedJvm(
    ensureJavaDirIsRoot(execPath),
    server.effectiveJavaOptions.supported,
  );

  if (details != null) {
    settingsJavaExecDetails.innerHTML = Lang.queryJS(
      "settings.java.selectedJava",
      { version: details.semverStr, vendor: details.vendor },
    );
  } else {
    settingsJavaExecDetails.innerHTML = Lang.queryJS(
      "settings.java.invalidSelection",
    );
  }
}

function populateJavaReqDesc(server) {
  settingsJavaReqDesc.innerHTML = Lang.queryJS("settings.java.requiresJava", {
    major: server.effectiveJavaOptions.suggestedMajor,
  });
}

function populateJvmOptsLink(server) {
  const major = server.effectiveJavaOptions.suggestedMajor;
  settingsJvmOptsLink.innerHTML = Lang.queryJS(
    "settings.java.availableOptions",
    { major: major },
  );
  if (major >= 12) {
    settingsJvmOptsLink.href = `https://docs.oracle.com/en/java/javase/${major}/docs/specs/man/java.html#extra-options-for-java`;
  } else if (major >= 11) {
    settingsJvmOptsLink.href =
      "https://docs.oracle.com/en/java/javase/11/tools/java.html#GUID-3B1CE181-CD30-4178-9602-230B800D4FAE";
  } else if (major >= 9) {
    settingsJvmOptsLink.href = `https://docs.oracle.com/javase/${major}/tools/java.htm`;
  } else {
    settingsJvmOptsLink.href = `https://docs.oracle.com/javase/${major}/docs/technotes/tools/${rl.platform === "win32" ? "windows" : "unix"}/java.html`;
  }
}

function bindMinMaxRam(server) {
  // Store maximum memory values.
  const SETTINGS_MAX_MEMORY = ConfigManager.getAbsoluteMaxRAM(
    server.rawServer.javaOptions?.ram,
  );
  const SETTINGS_MIN_MEMORY = ConfigManager.getAbsoluteMinRAM(
    server.rawServer.javaOptions?.ram,
  );

  // Set the max and min values for the ranged sliders.
  settingsMaxRAMRange.setAttribute("max", SETTINGS_MAX_MEMORY);
  settingsMaxRAMRange.setAttribute("min", SETTINGS_MIN_MEMORY);
  settingsMinRAMRange.setAttribute("max", SETTINGS_MAX_MEMORY);
  settingsMinRAMRange.setAttribute("min", SETTINGS_MIN_MEMORY);
}

/**
 * Prepare the Java tab for display.
 */
async function prepareJavaTab() {
  const server = (await DistroAPI.getDistribution()).getServerById(
    ConfigManager.getSelectedServer(),
  );
  bindMinMaxRam(server);
  bindRangeSlider(server);
  populateMemoryStatus();
  populateJavaReqDesc(server);
  populateJvmOptsLink(server);
}

/**
 * About Tab
 */

const settingsTabAbout = document.getElementById("settingsTabAbout");
const settingsAboutChangelogTitle = settingsTabAbout.getElementsByClassName(
  "settingsChangelogTitle",
)[0];
const settingsAboutChangelogText = settingsTabAbout.getElementsByClassName(
  "settingsChangelogText",
)[0];
const settingsAboutChangelogButton = settingsTabAbout.getElementsByClassName(
  "settingsChangelogButton",
)[0];

// Repair game files: the same validate + download a launch does, without launching.
const settingsRepairButton = document.getElementById("settingsRepairButton");
settingsRepairButton.onclick = async () => {
  const idle = settingsRepairButton.innerHTML;
  const say = (id, ph) => Lang.queryJS(`settings.repair.${id}`, ph);
  settingsRepairButton.disabled = true;
  let stats = "";
  try {
    const n = await rl.dl.repair(
      ConfigManager.getSelectedServer(),
      (p) => {
        settingsRepairButton.innerHTML = say("working", { percent: String(Math.round(p)) }) + stats;
      },
      (got, total) => { stats = downloadStats(got, total); },
    );
    settingsRepairButton.innerHTML = n > 0 ? say("done", { count: String(n) }) : say("clean");
  } catch (err) {
    console.error("Repair failed", err);
    settingsRepairButton.innerHTML = idle; // the dialog carries the message; no delay, so Retry can click it
    settingsRepairButton.disabled = false;
    setOverlayContent(
      say("failed"),
      String(err?.message || err),
      Lang.queryJS("landing.launch.retry"),
      Lang.queryJS("landing.launch.okay"),
    );
    setOverlayHandler(() => { toggleOverlay(false); settingsRepairButton.click(); });
    setDismissHandler(null);
    toggleOverlay(true, true);
    return;
  }
  setTimeout(() => {
    settingsRepairButton.innerHTML = idle;
    settingsRepairButton.disabled = false;
  }, 4000);
};

// Bind the devtools toggle button.
document.getElementById("settingsAboutDevToolsButton").onclick = (e) => {
  let window = rl.window;
  window.toggleDevTools();
};

/**
 * Return whether or not the provided version is a prerelease.
 *
 * @param {string} version The semver version to test.
 * @returns {boolean} True if the version is a prerelease, otherwise false.
 */
function isPrerelease(version) {
  return /^v?\d+\.\d+\.\d+-./.test(version.trim());
}

/**
 * Utility method to display version information on the
 * About and Update settings tabs.
 *
 * @param {string} version The semver version to display.
 * @param {Element} valueElement The value element.
 * @param {Element} titleElement The title element.
 * @param {Element} checkElement The check mark element.
 */
function populateVersionInformation(
  version,
  valueElement,
  titleElement,
  checkElement,
) {
  valueElement.innerHTML = version;
  if (isPrerelease(version)) {
    titleElement.innerHTML = Lang.queryJS("settings.about.preReleaseTitle");
    titleElement.style.color = "#ff886d";
    checkElement.style.background = "#ff886d";
  } else {
    titleElement.innerHTML = Lang.queryJS("settings.about.stableReleaseTitle");
    titleElement.style.color = null;
    checkElement.style.background = null;
  }
}

/**
 * Retrieve the version information and display it on the UI.
 */
function populateAboutVersionInformation() {
  populateVersionInformation(
    rl.app.getVersion(),
    document.getElementById("settingsAboutCurrentVersionValue"),
    document.getElementById("settingsAboutCurrentVersionTitle"),
    document.getElementById("settingsAboutCurrentVersionCheck"),
  );
}

/**
 * Shows the release notes of the current version (Rust renders and escapes them).
 */
async function populateReleaseNotes() {
  try {
    const version = "v" + rl.app.getVersion();
    const r = (await rl.changelog()).find((x) => x.tag === version);
    if (!r) return;
    settingsAboutChangelogTitle.textContent = r.title;
    settingsAboutChangelogText.innerHTML = r.content;
    settingsAboutChangelogButton.href = r.link;
  } catch (err) {
    settingsAboutChangelogText.textContent = Lang.queryJS(
      "settings.about.releaseNotesFailed",
    );
  }
}

/**
 * Prepare account tab for display.
 */
function prepareAboutTab() {
  populateAboutVersionInformation();
  populateReleaseNotes();
}

/**
 * Update Tab
 */

const settingsTabUpdate = document.getElementById("settingsTabUpdate");
const settingsUpdateTitle = document.getElementById("settingsUpdateTitle");
const settingsUpdateVersionCheck = document.getElementById(
  "settingsUpdateVersionCheck",
);
const settingsUpdateVersionTitle = document.getElementById(
  "settingsUpdateVersionTitle",
);
const settingsUpdateVersionValue = document.getElementById(
  "settingsUpdateVersionValue",
);
const settingsUpdateChangelogTitle = settingsTabUpdate.getElementsByClassName(
  "settingsChangelogTitle",
)[0];
const settingsUpdateChangelogText = settingsTabUpdate.getElementsByClassName(
  "settingsChangelogText",
)[0];
const settingsUpdateChangelogCont = settingsTabUpdate.getElementsByClassName(
  "settingsChangelogContainer",
)[0];
const settingsUpdateActionButton = document.getElementById(
  "settingsUpdateActionButton",
);

/**
 * Update the properties of the update action button.
 *
 * @param {string} text The new button text.
 * @param {boolean} disabled Optional. Disable or enable the button
 * @param {function} handler Optional. New button event handler.
 */
function settingsUpdateButtonStatus(text, disabled = false, handler = null) {
  settingsUpdateActionButton.innerHTML = text;
  settingsUpdateActionButton.disabled = disabled;
  if (handler != null) {
    settingsUpdateActionButton.onclick = handler;
  }
}

/**
 * Populate the update tab with relevant information.
 *
 * @param {Object} data The update data.
 */
function populateSettingsUpdateInformation(data) {
  if (data != null) {
    settingsUpdateTitle.innerHTML = isPrerelease(data.version)
      ? Lang.queryJS("settings.updates.newPreReleaseTitle")
      : Lang.queryJS("settings.updates.newReleaseTitle");
    settingsUpdateChangelogCont.style.display = null;
    settingsUpdateChangelogTitle.innerHTML = data.releaseName;
    settingsUpdateChangelogText.innerHTML = data.releaseNotes;
    populateVersionInformation(
      data.version,
      settingsUpdateVersionValue,
      settingsUpdateVersionTitle,
      settingsUpdateVersionCheck,
    );

    if (rl.platform === "darwin") {
      settingsUpdateButtonStatus(
        Lang.queryJS("settings.updates.downloadButton"),
        false,
        () => {
          shell.openExternal(data.darwindownload);
        },
      );
    } else {
      settingsUpdateButtonStatus(
        Lang.queryJS("settings.updates.downloadingButton"),
        true,
      );
    }
  } else {
    settingsUpdateTitle.innerHTML = Lang.queryJS(
      "settings.updates.latestVersionTitle",
    );
    settingsUpdateChangelogCont.style.display = "none";
    populateVersionInformation(
      rl.app.getVersion(),
      settingsUpdateVersionValue,
      settingsUpdateVersionTitle,
      settingsUpdateVersionCheck,
    );
    settingsUpdateButtonStatus(
      Lang.queryJS("settings.updates.checkForUpdatesButton"),
      false,
      () => {
        if (!isDev) {
          rl.updater.action("checkForUpdate");
          settingsUpdateButtonStatus(
            Lang.queryJS("settings.updates.checkingForUpdatesButton"),
            true,
          );
        }
      },
    );
  }
}

/**
 * Prepare update tab for display.
 *
 * @param {Object} data The update data.
 */
function prepareUpdateTab(data = null) {
  populateSettingsUpdateInformation(data);
}

/**
 * Settings preparation functions.
 */

/**
 * Prepare the entire settings UI.
 *
 * @param {boolean} first Whether or not it is the first load.
 */
async function prepareSettings(first = false) {
  if (first) {
    setupSettingsTabs();
    initSettingsValidators();
    prepareUpdateTab();
  } else {
    await prepareModsTab();
  }
  await initSettingsValues();
  prepareAccountsTab();
  await prepareJavaTab();
  prepareAboutTab();
}

// Prepare the settings UI on startup.
//prepareSettings(true)
