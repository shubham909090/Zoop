// Apart from commands.ts, so printing help loads none of the peer code.
/** The npm package leaves these out: most people use the Zoop app, and they weigh 70 MB. */
export const PARTS_HINT =
  'Running without the Zoop app needs three more parts. Install them once, then run this again:\n' +
  'npm install -g @zoophq/cli @roamhq/wrtc@0.10.0 @number0/iroh@1.2.0 agent-desktop@1.4.1';
export const usage = `Standalone · no desktop install on this computer
  zoop space NAME join | peer ... | watch | archive ...   independent computer or VM
  zoop vm list | start UUID  open a local VirtualBox guest for a separate desktop
  zoop join                 enter a private invite in this terminal
  zoop peer session         check access from another terminal
  zoop peer windows --group list apps on the approved computer
  zoop peer mcp             agent bridge for that session only
  zoop watch                open a private link to view the shared screen
  zoop here start [SITE]    allow local testing and optional background browsers
  zoop here windows         inspect your own computer from another terminal
  zoop archive list | show ID [offset] | share ID | delete-video ID FILENAME | clear ID

Desktop · use the running app for unprefixed commands`;
