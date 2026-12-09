/**
 * Script for welcome.ejs
 */
document.getElementById("welcomeButton").addEventListener("click", (e) => {
  // Straight to the Microsoft login; cancelling lands on the login options screen to try again.
  loginOptionsCancelEnabled(false); // False by default, be explicit.
  loginOptionsViewOnLoginSuccess = VIEWS.landing;
  loginOptionsViewOnLoginCancel = VIEWS.loginOptions;
  switchView(VIEWS.welcome, VIEWS.waiting, 500, 500, () => {
    rl.msft.login(VIEWS.landing, VIEWS.loginOptions);
  });
});
