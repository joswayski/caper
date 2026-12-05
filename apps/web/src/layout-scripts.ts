export const SIDEBAR_DEFAULT_WIDTH = 280;
export const SIDEBAR_MIN_WIDTH = 220;
export const SIDEBAR_MAX_WIDTH = 440;
export const SIDEBAR_STORAGE_KEY = "caper:channel-sidebar-width";

// Runs in the document head so server-rendered loading and hydrated content
// use the same saved width, without waiting for React to mount.
export const sidebarWidthScript = `try{const w=Number(localStorage.getItem('${SIDEBAR_STORAGE_KEY}'));if(w>=${SIDEBAR_MIN_WIDTH}&&w<=${SIDEBAR_MAX_WIDTH})document.documentElement.style.setProperty('--channel-sidebar-width',w+'px')}catch{}`;

export const MEMBERS_DEFAULT_WIDTH = 220;
export const MEMBERS_MIN_WIDTH = 220;
export const MEMBERS_MAX_WIDTH = 440;
export const MEMBERS_STORAGE_KEY = "caper:members-width";

// Runs in the document head so server-rendered loading and hydrated content
// use the same saved width, without waiting for React to mount.
export const membersWidthScript = `try{const w=Number(localStorage.getItem('${MEMBERS_STORAGE_KEY}'));if(w>=${MEMBERS_MIN_WIDTH}&&w<=${MEMBERS_MAX_WIDTH})document.documentElement.style.setProperty('--members-panel-width',w+'px')}catch{}`;
