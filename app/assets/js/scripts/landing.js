/**
 * Script for landing.html
 */
// Requirements
const { MojangRestAPI, getServerStatus } = rl.mojang;
const { RestResponseStatus, isDisplayableError, validateLocalFile } = rl.common;
const { downloadFile } = rl.dl;
const {
  validateSelectedJvm,
  ensureJavaDirIsRoot,
  javaExecFromRoot,
  discoverBestJvmInstallation,
  latestOpenJDK,
  extractJdk,
} = rl.java;

// Internal Requirements
const DiscordWrapper = rl.discord;

// Launch Elements
const launch_content = document.getElementById("launch_content");
const launch_details = document.getElementById("launch_details");
const launch_progress = document.getElementById("launch_progress");
const launch_progress_label = document.getElementById("launch_progress_label");
const launch_details_text = document.getElementById("launch_details_text");
const server_selection_button = document.getElementById(
  "server_selection_button",
);
const user_text = document.getElementById("user_text");

const loggerLanding = rl.getLogger("Landing");

/* Launch Progress Wrapper Functions */

/**
 * Show/hide the loading area.
 *
 * @param {boolean} loading True if the loading area should be shown, otherwise false.
 */
function toggleLaunchArea(loading) {
  if (loading) {
    launch_details.style.display = "flex";
    launch_content.style.display = "none";
  } else {
    launch_details.style.display = "none";
    launch_content.style.display = "inline-flex";
  }
}

/**
 * Set the details text of the loading area.
 *
 * @param {string} details The new text for the loading details.
 */
function setLaunchDetails(details) {
  launchDetailsBase = details;
  launch_details_text.innerHTML = details;
}

/**
 * Set the value of the loading progress bar and display that value.
 *
 * @param {number} percent Percentage (0-100)
 */
function setLaunchPercentage(percent) {
  launch_progress.setAttribute("max", 100);
  launch_progress.setAttribute("value", percent);
  launch_progress_label.innerHTML = percent + "%";
}

/**
 * Set the value of the OS progress bar and display that on the UI.
 *
 * @param {number} percent Percentage (0-100)
 */
let launchDetailsBase = ""; // the details line without the live stats
const MB = 1048576;
let lastStat = null;
/** " · 3.1 MB/s · 120/310 MB" (speed averaged over ~1s); also used by the settings repair. */
function downloadStats(got, total, withSize = true) {
  const now = Date.now();
  if (lastStat == null || got < lastStat.got) lastStat = { t: now, got, speed: 0 };
  else if (now - lastStat.t >= 1000) {
    lastStat = { t: now, got, speed: ((got - lastStat.got) / (now - lastStat.t)) * 1000 };
  }
  return ` · ${(lastStat.speed / MB).toFixed(1)} MB/s` + (withSize ? ` · ${Math.round(got / MB)}/${Math.round(total / MB)} MB` : "");
}

function setDownloadPercentage(percent) {
  rl.window.setProgressBar(percent / 100);
  setLaunchPercentage(percent);
}

/**
 * Enable or disable the launch button.
 *
 * @param {boolean} val True to enable, false to disable.
 */
function setLaunchEnabled(val) {
  document.getElementById("launch_button").disabled = !val;
}

// Bind launch button
document
  .getElementById("launch_button")
  .addEventListener("click", async (e) => {
    if (proc) {
      loggerLanding.info("Killing game..");
      killed = true;
      rl.launch.kill(spawnedId);
      return;
    }
    loggerLanding.info("Launching game..");
    try {
      const server = (await DistroAPI.getDistribution()).getServerById(
        ConfigManager.getSelectedServer(),
      );
      const jExe = ConfigManager.getJavaExecutable(
        ConfigManager.getSelectedServer(),
      );
      if (jExe == null) {
        await asyncSystemScan(server.effectiveJavaOptions);
      } else {
        setLaunchDetails(Lang.queryJS("landing.launch.pleaseWait"));
        toggleLaunchArea(true);
        setLaunchPercentage(0, 100);

        const details = await validateSelectedJvm(
          ensureJavaDirIsRoot(jExe),
          server.effectiveJavaOptions.supported,
        );
        if (details != null) {
          loggerLanding.info("Jvm Details", details);
          await dlAsync();
        } else {
          await asyncSystemScan(server.effectiveJavaOptions);
        }
      }
    } catch (err) {
      loggerLanding.error("Unhandled error in during launch process.", err);
      showLaunchFailure(
        Lang.queryJS("landing.launch.failureTitle"),
        Lang.queryJS("landing.launch.failureText"),
      );
    }
  });

// Bind settings button
document.getElementById("settingsMediaButton").onclick = async (e) => {
  await prepareSettings();
  switchView(getCurrentView(), VIEWS.settings);
};

// Bind selected account
function updateSelectedAccount(authUser) {
  let username = Lang.queryJS("landing.selectedAccount.noAccountSelected");
  if (authUser != null) {
    if (authUser.displayName != null) {
      username = authUser.displayName;
    }
    if (authUser.uuid != null) {
      document.getElementById("avatarContainer").style.backgroundImage =
        `url('https://mc-heads.net/head/${authUser.uuid}/80')`;
    }
  }
  user_text.innerHTML = username;
}
updateSelectedAccount(ConfigManager.getSelectedAccount());

// Bind selected server
function updateSelectedServer(serv) {
  if (getCurrentView() === VIEWS.settings) {
    fullSettingsSave();
  }
  ConfigManager.setSelectedServer(serv != null ? serv.rawServer.id : null);
  ConfigManager.save();
  server_selection_button.innerHTML =
    "&#8226; " +
    (serv != null ? serv.rawServer.name : Lang.queryJS("landing.noSelection"));
  if (getCurrentView() === VIEWS.settings) {
    animateSettingsTabRefresh();
  }
  setLaunchEnabled(serv != null);
}
// Real text is set in uibinder.js on distributionIndexDone.
server_selection_button.innerHTML =
  "&#8226; " + Lang.queryJS("landing.selectedServer.loading");
server_selection_button.onclick = async (e) => {
  e.target.blur();
  await toggleServerSelection(true);
};

// Bind avatar overlay button.
document.getElementById("avatarOverlay").onclick = async (e) => {
  e.target.blur();
  await toggleAccountSelection(true, true);
};

// Update Mojang Status Color
const refreshMojangStatuses = async function () {
  loggerLanding.info("Refreshing Mojang Statuses..");

  let status = "grey";
  let tooltipEssentialHTML = "";
  let tooltipNonEssentialHTML = "";

  const response = await MojangRestAPI.status();
  let statuses;
  if (response.responseStatus === RestResponseStatus.SUCCESS) {
    statuses = response.data;
  } else {
    loggerLanding.warn("Unable to refresh Mojang service status.");
    statuses = MojangRestAPI.getDefaultStatuses();
  }

  let greenCount = 0;
  let greyCount = 0;

  for (let i = 0; i < statuses.length; i++) {
    const service = statuses[i];

    const tooltipHTML = `<div class="mojangStatusContainer">
            <span class="mojangStatusIcon" style="color: ${MojangRestAPI.statusToHex(service.status)};">&#8226;</span>
            <span class="mojangStatusName">${service.name}</span>
        </div>`;
    if (service.essential) {
      tooltipEssentialHTML += tooltipHTML;
    } else {
      tooltipNonEssentialHTML += tooltipHTML;
    }

    if (service.status === "yellow" && status !== "red") {
      status = "yellow";
    } else if (service.status === "red") {
      status = "red";
    } else {
      if (service.status === "grey") {
        ++greyCount;
      }
      ++greenCount;
    }
  }

  if (greenCount === statuses.length) {
    if (greyCount === statuses.length) {
      status = "grey";
    } else {
      status = "green";
    }
  }

  document.getElementById("mojangStatusEssentialContainer").innerHTML =
    tooltipEssentialHTML;
  document.getElementById("mojangStatusNonEssentialContainer").innerHTML =
    tooltipNonEssentialHTML;
  document.getElementById("mojang_status_icon").style.color =
    MojangRestAPI.statusToHex(status);
};

// One dot + label + value row of the status tooltip, styled like the service status ones.
const tipRow = (color, name, value) =>
  `<div class="mojangStatusContainer"><span class="mojangStatusIcon" style="color: ${color};">&#8226;</span><span class="mojangStatusName">${name}</span><span class="serverTipValue">${value}</span></div>`;

const escapeHtml = (t) => String(t).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
const nameRow = (html) => `<div class="mojangStatusName serverTipName">${html}</div>`;

const refreshServerStatus = async (fade = false) => {
  loggerLanding.info("Refreshing Server Status");
  const serv = (await DistroAPI.getDistribution()).getServerById(
    ConfigManager.getSelectedServer(),
  );

  let pLabel = Lang.queryJS("landing.serverStatus.server");
  let pVal = Lang.queryJS("landing.serverStatus.offline");
  let dot = "#c32625";
  let tip = tipRow(dot, pLabel, pVal);

  try {
    const servStat = await getServerStatus(47, serv.hostname, serv.port);
    pLabel = Lang.queryJS("landing.serverStatus.players");
    pVal = servStat.players.online + "/" + servStat.players.max;
    const ms = servStat.latency;
    dot = ms < 100 ? "#23aa23" : ms < 250 ? "#e8e18b" : "#e86060";
    tip = tipRow("#23aa23", pLabel, pVal) + tipRow(dot, Lang.queryJS("landing.serverStatus.pingLabel"), ms + " ms");
    const rows = (servStat.players.sample || []).map((p) => p.name).filter(Boolean).map(escapeHtml);
    if (rows.length) {
      const more = servStat.players.online - rows.length;
      if (more > 0) rows.push(Lang.queryJS("landing.serverStatus.andMore", { count: String(more) }));
      tip +=
        `<div id="serverTipOnline"><div class="mojangStatusNEBar"></div><span>${Lang.queryJS("landing.serverStatus.onlineTitle")}</span><div class="mojangStatusNEBar"></div></div>` +
        rows.map(nameRow).join("");
    }
  } catch (err) {
    loggerLanding.warn("Unable to refresh server status, assuming offline.");
    loggerLanding.debug(err);
  }
  document.getElementById("server_ping_dot").style.background = dot;
  document.getElementById("server_status_rows").innerHTML = tip;
  if (fade) {
    $("#server_status_wrapper").fadeOut(250, () => {
      document.getElementById("landingPlayerLabel").innerHTML = pLabel;
      document.getElementById("player_count").innerHTML = pVal;
      $("#server_status_wrapper").fadeIn(500);
    });
  } else {
    document.getElementById("landingPlayerLabel").innerHTML = pLabel;
    document.getElementById("player_count").innerHTML = pVal;
  }
};

refreshMojangStatuses();
// Server Status is refreshed in uibinder.js on distributionIndexDone.

// Refresh statuses every hour. The status page itself refreshes every day so...
let mojangStatusListener = setInterval(
  () => refreshMojangStatuses(true),
  60 * 60 * 1000,
);
// Set refresh rate to once every minute.
let serverStatusListener = setInterval(() => refreshServerStatus(true), 60000);

/**
 * Shows an error overlay, toggles off the launch area.
 *
 * @param {string} title The overlay title.
 * @param {string} desc The overlay description.
 */
function showLaunchFailure(title, desc, onRetry = null) {
  setOverlayContent(
    title,
    desc,
    Lang.queryJS(onRetry ? "landing.launch.retry" : "landing.launch.okay"),
    onRetry ? Lang.queryJS("landing.launch.okay") : undefined,
  );
  // Retry re-runs validation, so files that already finished downloading are skipped.
  setOverlayHandler(onRetry ? () => { toggleOverlay(false); onRetry(); } : null);
  setDismissHandler(null);
  toggleOverlay(true);
  toggleLaunchArea(false);
}

/* Launcher changelog */

/**
 * Once per launcher update, show that release's notes. A fresh install (nothing seen yet) is only
 * marked. Resolves when the dialog is dismissed or there is nothing to show, never rejects.
 */
async function showLauncherChangelog() {
  const version = rl.app.getVersion();
  const seen = localStorage.getItem("rl.launcherVersionSeen");
  if (seen === version) return;
  if (!seen) return localStorage.setItem("rl.launcherVersionSeen", version);
  try {
    const r = (await rl.changelog()).find((x) => x.tag === "v" + version);
    if (!r) return; // notes not published (yet): try again next start
    localStorage.setItem("rl.launcherVersionSeen", version);
    await new Promise((resolve) => {
      setOverlayContent(
        Lang.queryJS("landing.launcherChangelog.title", { version }),
        r.content,
        Lang.queryJS("landing.launch.okay"),
      );
      setOverlayHandler(() => {
        toggleOverlay(false);
        resolve();
      });
      toggleOverlay(true);
    });
  } catch (err) {
    rl.getLogger("LauncherChangelog").warn("Could not load the release notes.", err);
  }
}

/* Modpack changelog */

const packSeenKey = (serv) => `rl.packVersionSeen.${serv.rawServer.id}`;

/** Remember the current pack version as seen (fresh installs have nothing to be told about). */
function markPackSeen(serv) {
  if (serv?.rawServer.version)
    localStorage.setItem(packSeenKey(serv), serv.rawServer.version);
}

/**
 * Once per pack update, list what changed. The notes come from `app/assets/changelog.md` on GitHub
 * (`## <version>` sections, newest first); sections newer than the last version this install has seen
 * are shown. Unknown last version (an update from before this existed) shows only the newest one.
 * Nothing is shown, or marked seen, while the file has no section for the pack's current version.
 */
async function showPackChangelog(serv) {
  const version = serv?.rawServer.version;
  if (!version) return;
  const seen = localStorage.getItem(packSeenKey(serv));
  if (seen === version) return;
  let entries;
  try {
    entries = await rl.packChangelog();
  } catch (err) {
    rl.getLogger("PackChangelog").warn(
      "Could not load the pack changelog.",
      err,
    );
    return;
  }
  if (entries[0]?.version !== version) return;
  const at = entries.findIndex((e) => e.version === seen);
  const news = entries.slice(0, at === -1 ? 1 : at);
  markPackSeen(serv);
  const html = news
    .map((e) => `<strong>${e.version}</strong>${e.content}`)
    .join("");
  setOverlayContent(
    Lang.queryJS("landing.packChangelog.title"),
    html,
    Lang.queryJS("landing.launch.okay"),
  );
  setOverlayHandler(null);
  toggleOverlay(true);
}

/**
 * The game exited with an error: show the likely cause, offer the live log and a copyable report.
 */
function showCrashDialog(code, serverId, output) {
  const report = `RedLauncher crash report\nExit code: ${code}\nServer: ${serverId}\nOS: ${navigator.userAgent}\n\n${output}`;
  // Last line that looks like the cause (exception / fatal error), HTML-escaped.
  const cause = output
    .split(/\r?\n/)
    .filter((l) => /\b(FATAL|SEVERE)\b|Exception|Error:|Caused by:/.test(l) && !/^\s+at /.test(l))
    .pop();
  const causeHtml = cause
    ? `<br><br><code>${escapeHtml(cause.trim().slice(0, 300))}</code>`
    : "";
  setOverlayContent(
    Lang.queryJS("landing.crash.title"),
    Lang.queryJS("landing.crash.desc", { code: String(code) }) + causeHtml,
    Lang.queryJS("landing.crash.viewLog"),
    Lang.queryJS("landing.crash.copyReport"),
  );
  setOverlayHandler(() => {
    toggleOverlay(false);
    document.getElementById("gameLogButton").click();
  });
  setDismissHandler(() => {
    copy(report);
    toggleOverlay(false);
  });
  toggleOverlay(true, true);
}

/* System (Java) Scan */

/**
 * Asynchronously scan the system for valid Java installations.
 *
 * @param {boolean} launchAfter Whether we should begin to launch after scanning.
 */
async function asyncSystemScan(effectiveJavaOptions, launchAfter = true) {
  setLaunchDetails(Lang.queryJS("landing.systemScan.checking"));
  toggleLaunchArea(true);
  setLaunchPercentage(0, 100);
  launch_content.classList.remove("gameRunning");
  gameLogPanel.classList.remove("open");

  const jvmDetails = await discoverBestJvmInstallation(
    ConfigManager.getDataDirectory(),
    effectiveJavaOptions.supported,
  );

  if (jvmDetails == null) {
    // If the result is null, no valid Java installation was found.
    // Show this information to the user.
    setOverlayContent(
      Lang.queryJS("landing.systemScan.noCompatibleJava"),
      Lang.queryJS("landing.systemScan.installJavaMessage", {
        major: effectiveJavaOptions.suggestedMajor,
      }),
      Lang.queryJS("landing.systemScan.installJava"),
      Lang.queryJS("landing.systemScan.installJavaManually"),
    );
    setOverlayHandler(() => {
      setLaunchDetails(Lang.queryJS("landing.systemScan.javaDownloadPrepare"));
      toggleOverlay(false);

      try {
        downloadJava(effectiveJavaOptions, launchAfter);
      } catch (err) {
        loggerLanding.error("Unhandled error in Java Download", err);
        showLaunchFailure(
          Lang.queryJS("landing.systemScan.javaDownloadFailureTitle"),
          Lang.queryJS("landing.systemScan.javaDownloadFailureText"),
        );
      }
    });
    setDismissHandler(() => {
      $("#overlayContent").fadeOut(250, () => {
        //$('#overlayDismiss').toggle(false)
        setOverlayContent(
          Lang.queryJS("landing.systemScan.javaRequired", {
            major: effectiveJavaOptions.suggestedMajor,
          }),
          Lang.queryJS("landing.systemScan.javaRequiredMessage", {
            major: effectiveJavaOptions.suggestedMajor,
          }),
          Lang.queryJS("landing.systemScan.javaRequiredDismiss"),
          Lang.queryJS("landing.systemScan.javaRequiredCancel"),
        );
        setOverlayHandler(() => {
          toggleLaunchArea(false);
          toggleOverlay(false);
        });
        setDismissHandler(() => {
          toggleOverlay(false, true);

          asyncSystemScan(effectiveJavaOptions, launchAfter);
        });
        $("#overlayContent").fadeIn(250);
      });
    });
    toggleOverlay(true, true);
  } else {
    // Java installation found, use this to launch the game.
    const javaExec = javaExecFromRoot(jvmDetails.path);
    ConfigManager.setJavaExecutable(
      ConfigManager.getSelectedServer(),
      javaExec,
    );
    ConfigManager.save();

    // We need to make sure that the updated value is on the settings UI.
    // Just incase the settings UI is already open.
    settingsJavaExecVal.value = javaExec;
    await populateJavaExecDetails(settingsJavaExecVal.value);

    // TODO Callback hell, refactor
    // TODO Move this out, separate concerns.
    if (launchAfter) {
      await dlAsync();
    }
  }
}

async function downloadJava(effectiveJavaOptions, launchAfter = true) {
  // TODO Error handling.
  // asset can be null.
  const asset = await latestOpenJDK(
    effectiveJavaOptions.suggestedMajor,
    ConfigManager.getDataDirectory(),
    effectiveJavaOptions.distribution,
  );

  if (asset == null) {
    throw new Error(Lang.queryJS("landing.downloadJava.findJdkFailure"));
  }

  let received = 0;
  await downloadFile(asset.url, asset.path, ({ transferred }) => {
    received = transferred;
    setDownloadPercentage(Math.trunc((transferred / asset.size) * 100));
  });

  if (received != asset.size) {
    loggerLanding.warn(
      `Java Download: Expected ${asset.size} bytes but received ${received}`,
    );
    if (!(await validateLocalFile(asset.path, asset.algo, asset.hash))) {
      loggerLanding.error(`Hashes do not match, ${asset.id} may be corrupted.`);
      // Don't know how this could happen, but report it.
      throw new Error(
        Lang.queryJS("landing.downloadJava.javaDownloadCorruptedError"),
      );
    }
  }

  // Extract
  // Show installing progress bar.
  rl.window.setProgressBar(2);

  // Wait for extration to complete.
  const eLStr = Lang.queryJS("landing.downloadJava.extractingJava");
  let dotStr = "";
  setLaunchDetails(eLStr);
  const extractListener = setInterval(() => {
    if (dotStr.length >= 3) {
      dotStr = "";
    } else {
      dotStr += ".";
    }
    setLaunchDetails(eLStr + dotStr);
  }, 750);

  const newJavaExec = await extractJdk(asset.path);

  // Extraction complete, remove the loading from the OS progress bar.
  rl.window.setProgressBar(-1);

  // Extraction completed successfully.
  ConfigManager.setJavaExecutable(
    ConfigManager.getSelectedServer(),
    newJavaExec,
  );
  ConfigManager.save();

  clearInterval(extractListener);
  setLaunchDetails(Lang.queryJS("landing.downloadJava.javaInstalled"));

  // TODO Callback hell
  // Refactor the launch functions
  asyncSystemScan(effectiveJavaOptions, launchAfter);
}

// Keep reference to Minecraft Process
let proc;
let spawnedId;
let killed = false;

// Live game log: kept after the game exits so a crash can still be read; reset on the next launch.
const GAME_LOG_MAX = 256 * 1024;
const GAME_LOG_LINES = 4000; // rendered lines; the raw text above is what Copy gives
let gameLog = "";
let gameLogPending = ""; // trailing partial line
const gameLogPanel = document.getElementById("gameLogPanel");
const gameLogText = document.getElementById("gameLogText");
const gameLogCount = document.getElementById("gameLogCount");
const gameLogLatest = document.getElementById("gameLogLatest");
const gameLogAtBottom = () => gameLogText.scrollTop + gameLogText.clientHeight >= gameLogText.scrollHeight - 24;
function gameLogLine(line) {
  const el = document.createElement("div");
  el.textContent = line || " ";
  if (/\b(FATAL|ERROR|SEVERE)\b|Exception|^\s+at |Caused by:/.test(line)) el.className = "err";
  else if (/\bWARN(ING)?\b/.test(line)) el.className = "warn";
  else if (/\b(DEBUG|TRACE)\b/.test(line)) el.className = "dim";
  return el;
}
function renderGameLog(text, reset) {
  if (reset) {
    gameLogText.textContent = "";
    gameLogPending = "";
  }
  const lines = (gameLogPending + text).split(/\r?\n/);
  gameLogPending = lines.pop();
  const frag = document.createDocumentFragment();
  for (const l of lines) frag.appendChild(gameLogLine(l));
  gameLogText.appendChild(frag);
  while (gameLogText.childElementCount > GAME_LOG_LINES) gameLogText.firstChild.remove();
  gameLogCount.textContent = gameLogText.childElementCount + " lines";
}
function appendGameLog(data) {
  gameLog = (gameLog + data).slice(-GAME_LOG_MAX);
  if (!gameLogPanel.classList.contains("open")) return;
  const stick = gameLogAtBottom();
  renderGameLog(data, false);
  if (stick) gameLogText.scrollTop = gameLogText.scrollHeight;
  else gameLogLatest.classList.add("show");
}
document.getElementById("gameLogButton").onclick = () => {
  renderGameLog(gameLog + "\n", true);
  gameLogPanel.classList.add("open");
  gameLogText.scrollTop = gameLogText.scrollHeight; // fires onscroll, which hides the pill
};
gameLogText.onscroll = () => {
  if (gameLogAtBottom()) gameLogLatest.classList.remove("show");
};
gameLogLatest.onclick = () => {
  gameLogText.scrollTop = gameLogText.scrollHeight;
};
const closeGameLog = () => gameLogPanel.classList.remove("open");
document.getElementById("gameLogClose").onclick = closeGameLog;
gameLogPanel.onclick = (e) => e.target === gameLogPanel && closeGameLog();
const gameLogFilters = [...document.querySelectorAll("#gameLogFilters button")];
gameLogFilters.forEach((btn) => {
  btn.onclick = () => {
    gameLogFilters.forEach((b) => b.classList.toggle("active", b === btn));
    gameLogPanel.dataset.filter = btn.dataset.level;
  };
});
document.getElementById("gameLogCopy").onclick = (e) => {
  copy(gameLog);
  const btn = e.currentTarget;
  const idle = btn.textContent;
  btn.textContent = Lang.queryJS("landing.logs.copied");
  setTimeout(() => (btn.textContent = idle), 1200);
};
const launchButton = document.getElementById("launch_button");
const playText = launchButton.textContent;
// Is DiscordRPC enabled
let hasRPC = false;
// Joined server regex
// Change this if your server uses something different.
const GAME_JOINED_REGEX = /\[.+\]: Sound engine started/;
const GAME_LAUNCH_REGEX =
  /^\[.+\]: (?:MinecraftForge .+ Initialized|ModLauncher .+ starting: .+|Loading Minecraft .+ with Fabric Loader .+)$/;

async function dlAsync() {
  const loggerLaunchSuite = rl.getLogger("LaunchSuite");

  setLaunchDetails(Lang.queryJS("landing.dlAsync.loadingServerInfo"));

  let distro;

  try {
    distro = await DistroAPI.refreshDistributionOrFallback();
    onDistroRefresh(distro);
  } catch (err) {
    loggerLaunchSuite.error("Unable to refresh distribution index.", err);
    showLaunchFailure(
      Lang.queryJS("landing.dlAsync.fatalError"),
      Lang.queryJS("landing.dlAsync.unableToLoadDistributionIndex"),
    );
    return;
  }

  const serv = distro.getServerById(ConfigManager.getSelectedServer());

  const authUser = ConfigManager.getSelectedAccount();
  if (authUser == null) {
    loggerLanding.error("You must be logged into an account.");
    return;
  }

  setLaunchDetails(Lang.queryJS("landing.dlAsync.pleaseWait"));
  toggleLaunchArea(true);
  setLaunchPercentage(0, 100);

  // Rust validates, downloads, builds the command line and starts the game; we only draw its progress.
  const unlisten = await rl.launch.onEvent(({ kind, value }) => {
    if (kind === "details") setLaunchDetails(value);
    else if (kind === "launch") setLaunchPercentage(value);
    else if (kind === "download") setDownloadPercentage(value);
    else if (kind === "bytes") launch_details_text.innerHTML = launchDetailsBase + downloadStats(value[0], value[1]);
  });
  let result;
  try {
    result = await rl.launch.start(serv.rawServer.id);
  } finally {
    unlisten();
    // Remove download bar.
    rl.window.setProgressBar(-1);
  }
  if (result.failure) {
    loggerLaunchSuite.error("Error during launch", result.failure);
    showLaunchFailure(result.failure.title, result.failure.desc, result.failure.retry && dlAsync);
    return;
  }

  {
    loggerLaunchSuite.info(`Game started for ${authUser.displayName}.`);

    // const SERVER_JOINED_REGEX = /\[.+\]: \[CHAT\] [a-zA-Z0-9_]{1,16} joined the game/
    const SERVER_JOINED_REGEX = new RegExp(
      `\\[.+\\]: \\[CHAT\\] ${authUser.displayName} joined the game`,
    );

    const onLoadComplete = () => {
      toggleLaunchArea(false);
      if (hasRPC) {
        DiscordWrapper.updateDetails(Lang.queryJS("landing.discord.loading"));
        proc.stdout.on("data", gameStateChange);
      }
      proc.stdout.removeListener("data", tempListener);
      proc.stderr.removeListener("data", gameErrorListener);
    };
    // Attach a temporary listener to the client output.
    // Will wait for a certain bit of text meaning that
    // the client application has started, and we can hide
    // the progress bar stuff.
    const tempListener = function (data) {
      if (GAME_LAUNCH_REGEX.test(data.trim())) {
        onLoadComplete();
      }
    };

    // Listener for Discord RPC.
    const gameStateChange = function (data) {
      data = data.trim();
      if (SERVER_JOINED_REGEX.test(data)) {
        DiscordWrapper.updateDetails(Lang.queryJS("landing.discord.joined"));
      } else if (GAME_JOINED_REGEX.test(data)) {
        DiscordWrapper.updateDetails(Lang.queryJS("landing.discord.joining"));
      }
    };

    const gameErrorListener = function (data) {
      data = data.trim();
      if (
        data.indexOf(
          "Could not find or load main class net.minecraft.launchwrapper.Launch",
        ) > -1
      ) {
        loggerLaunchSuite.error(
          "Game launch failed, LaunchWrapper was not downloaded properly.",
        );
        showLaunchFailure(
          Lang.queryJS("landing.dlAsync.errorDuringLaunchTitle"),
          Lang.queryJS("landing.dlAsync.launchWrapperNotDownloaded"),
        );
      }
    };

    try {
      proc = rl.launch.attach(result.spawned);
      spawnedId = result.spawned;
      launch_content.classList.add("gameRunning");
      launchButton.textContent = Lang.queryJS("landing.launch.killButton");

      // Bind listeners to stdout.
      proc.stdout.on("data", tempListener);
      proc.stderr.on("data", gameErrorListener);

      // Keep the tail of the game's output for the crash report.
      let tail = "";
      gameLog = "";
      const keepTail = (data) => {
        tail = (tail + data).slice(-16384);
        appendGameLog(data);
      };
      proc.stdout.on("data", keepTail);
      proc.stderr.on("data", keepTail);
      proc.on("close", (code) => {
        proc = null;
        launchButton.textContent = playText;
        const wasKilled = killed;
        killed = false;
        if (!wasKilled && typeof code === "number" && code !== 0) {
          showCrashDialog(code, serv.rawServer.id, tail);
        }
      });

      // Init Discord Hook
      if (
        distro.rawDistribution.discord != null &&
        serv.rawServer.discord != null
      ) {
        DiscordWrapper.initRPC(
          distro.rawDistribution.discord,
          serv.rawServer.discord,
        );
        hasRPC = true;
        proc.on("close", (code, signal) => {
          loggerLaunchSuite.info("Shutting down Discord Rich Presence..");
          DiscordWrapper.shutdownRPC();
          hasRPC = false;
        });
      }
    } catch (err) {
      loggerLaunchSuite.error("Error during launch", err);
      showLaunchFailure(
        Lang.queryJS("landing.dlAsync.errorDuringLaunchTitle"),
        Lang.queryJS("landing.dlAsync.checkConsoleForDetails"),
      );
    }
  }
}

/**
 * News Loading Functions
 */

// DOM Cache
const newsContent = document.getElementById("newsContent");
const newsArticleContentScrollable = document.getElementById(
  "newsArticleContentScrollable",
);
const nELoadSpan = document.getElementById("nELoadSpan");

// News slide caches.
let newsActive = false;
let newsGlideCount = 0;

/**
 * Show the news UI via a slide animation.
 *
 * @param {boolean} up True to slide up, otherwise false.
 */
function slide_(up) {
  const lCUpper = document.querySelector("#landingContainer > #upper");
  const lCLLeft = document.querySelector("#landingContainer > #lower > #left");
  const lCLCenter = document.querySelector(
    "#landingContainer > #lower > #center",
  );
  const lCLRight = document.querySelector(
    "#landingContainer > #lower > #right",
  );
  const newsBtn = document.querySelector(
    "#landingContainer > #lower > #center #content",
  );
  const landingContainer = document.getElementById("landingContainer");
  const newsContainer = document.querySelector(
    "#landingContainer > #newsContainer",
  );

  newsGlideCount++;

  if (up) {
    lCUpper.style.top = "-200vh";
    lCLLeft.style.top = "-200vh";
    lCLCenter.style.top = "-200vh";
    lCLRight.style.top = "-200vh";
    newsBtn.style.top = "130vh";
    newsContainer.style.top = "0px";
    //date.toLocaleDateString('en-US', {month: 'short', day: 'numeric', year: 'numeric', hour: 'numeric', minute: 'numeric'})
    //landingContainer.style.background = 'rgba(29, 29, 29, 0.55)'
    landingContainer.style.background = "rgba(0, 0, 0, 0.50)";
    setTimeout(() => {
      if (newsGlideCount === 1) {
        lCLCenter.style.transition = "none";
        newsBtn.style.transition = "none";
      }
      newsGlideCount--;
    }, 2000);
  } else {
    setTimeout(() => {
      newsGlideCount--;
    }, 2000);
    landingContainer.style.background = null;
    lCLCenter.style.transition = null;
    newsBtn.style.transition = null;
    newsContainer.style.top = "100%";
    lCUpper.style.top = "0px";
    lCLLeft.style.top = "0px";
    lCLCenter.style.top = "0px";
    lCLRight.style.top = "0px";
    newsBtn.style.top = "10px";
  }
}

// Bind news button.
document.getElementById("newsButton").onclick = () => {
  // Toggle tabbing.
  if (newsActive) {
    $("#landingContainer *").removeAttr("tabindex");
    $("#newsContainer *").attr("tabindex", "-1");
  } else {
    $("#landingContainer *").attr("tabindex", "-1");
    $("#newsContainer, #newsContainer *, #lower, #lower #center *").removeAttr(
      "tabindex",
    );
    if (newsAlertShown) {
      $("#newsButtonAlert").fadeOut(2000);
      newsAlertShown = false;
      ConfigManager.setNewsCacheDismissed(true);
      ConfigManager.save();
    }
  }
  slide_(!newsActive);
  newsActive = !newsActive;
};

// Array to store article meta.
let newsArr = null;

// News load animation listener.
let newsLoadingListener = null;

/**
 * Set the news loading animation.
 *
 * @param {boolean} val True to set loading animation, otherwise false.
 */
function setNewsLoading(val) {
  if (val) {
    const nLStr = Lang.queryJS("landing.news.checking");
    let dotStr = "..";
    nELoadSpan.innerHTML = nLStr + dotStr;
    newsLoadingListener = setInterval(() => {
      if (dotStr.length >= 3) {
        dotStr = "";
      } else {
        dotStr += ".";
      }
      nELoadSpan.innerHTML = nLStr + dotStr;
    }, 750);
  } else {
    if (newsLoadingListener != null) {
      clearInterval(newsLoadingListener);
      newsLoadingListener = null;
    }
  }
}

// Bind retry button.
newsErrorRetry.onclick = () => {
  $("#newsErrorFailed").fadeOut(250, () => {
    initNews();
    $("#newsErrorLoading").fadeIn(250);
  });
};

newsArticleContentScrollable.onscroll = (e) => {
  if (e.target.scrollTop > 15) {
    newsContent.setAttribute("scrolled", "");
  } else {
    newsContent.removeAttribute("scrolled");
  }
};

let newsAlertShown = false;

/**
 * Show the news alert indicating there is new news.
 */
function showNewsAlert() {
  newsAlertShown = true;
  $(newsButtonAlert).fadeIn(250);
}

async function digestMessage(str) {
  const msgUint8 = new TextEncoder().encode(str);
  const hashBuffer = await crypto.subtle.digest("SHA-1", msgUint8);
  const hashArray = Array.from(new Uint8Array(hashBuffer));
  const hashHex = hashArray
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
  return hashHex;
}

/**
 * Initialize News UI. This will load the news and prepare
 * the UI accordingly.
 *
 * @returns {Promise.<void>} A promise which resolves when the news
 * content has finished loading and transitioning.
 */
async function initNews() {
  setNewsLoading(true);

  const news = await loadNews();

  newsArr = news?.articles || null;

  if (newsArr == null) {
    // News Loading Failed
    setNewsLoading(false);

    await $("#newsErrorLoading").fadeOut(250).promise();
    await $("#newsErrorFailed").fadeIn(250).promise();
  } else if (newsArr.length === 0) {
    // No News Articles
    setNewsLoading(false);

    ConfigManager.setNewsCache({
      date: null,
      content: null,
      dismissed: false,
    });
    ConfigManager.save();

    await $("#newsErrorLoading").fadeOut(250).promise();
    await $("#newsErrorNone").fadeIn(250).promise();
  } else {
    // Success
    setNewsLoading(false);

    const lN = newsArr[0];
    const cached = ConfigManager.getNewsCache();
    let newHash = await digestMessage(lN.content);
    let newDate = new Date(lN.date);
    if (Number.isNaN(+newDate)) newDate = new Date(0); // the heading date is free text
    let isNew = false;

    if (cached.date != null && cached.content != null) {
      if (new Date(cached.date) >= newDate) {
        // Compare Content
        if (cached.content !== newHash) {
          isNew = true;
          showNewsAlert();
        } else {
          if (!cached.dismissed) {
            isNew = true;
            showNewsAlert();
          }
        }
      } else {
        isNew = true;
        showNewsAlert();
      }
    } else {
      isNew = true;
      showNewsAlert();
    }

    if (isNew) {
      ConfigManager.setNewsCache({
        date: newDate.getTime(),
        content: newHash,
        dismissed: false,
      });
      ConfigManager.save();
    }

    await $("#newsErrorContainer").fadeOut(250).promise();
    renderTimeline(newsArr);
    await $("#newsContent").fadeIn(250).promise();
  }
}

/**
 * Add keyboard controls to the news UI. Left and right arrows toggle
 * between articles. If you are on the landing page, the up arrow will
 * open the news UI.
 */
document.addEventListener("keydown", (e) => {
  if (!newsActive) {
    if (getCurrentView() === VIEWS.landing) {
      if (e.key === "ArrowUp") {
        document.getElementById("newsButton").click();
      }
    }
  }
});

/**
 * Render every entry as a vertical timeline (newest first).
 *
 * @param {Object[]} articles The change log entries (`title`, `date`, `content` as HTML).
 */
function renderTimeline(articles) {
  const esc = (t) =>
    String(t ?? "").replace(
      /[&<>"]/g,
      (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c],
    );
  newsArticleContentScrollable.innerHTML =
    '<ol class="newsTimeline">' +
    articles
      .map(
        (a) =>
          `<li class="newsTimelineItem"><div class="newsTimelineHead"><span class="newsTimelineTitle">${esc(a.title)}</span>${a.date ? `<span class="newsTimelineDate">${esc(a.date)}</span>` : ""}</div><div class="newsTimelineBody">${a.content}</div></li>`,
      )
      .join("") +
    "</ol>";
}

/**
 * Load the change logs (the CDN changelog.md, see `showPackChangelog`).
 */
async function loadNews() {
  try {
    const articles = (await rl.packChangelog()).map((e) => ({
      title: `v${e.version}`,
      date: e.date,
      content: e.content,
      comments: "",
    }));
    return { articles };
  } catch (err) {
    loggerLanding.error("Unable to load the change logs.", err);
    return { articles: null };
  }
}
