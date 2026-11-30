export default function Wordmark() {
  return (
    <span className="wordmark">
      <a className="wordmark-home" href="/" aria-label="Caper home">
        <img className="wordmark-letters" src="/caper-wordmark-letters.svg" alt="" width="1042" height="276" />
      </a>
      <a className="wordmark-character" href="/clicker" aria-label="Caper Clicker" title="Caper Clicker">
        <img src="/caper-face.svg?v=4" alt="" width="256" height="256" />
      </a>
    </span>
  );
}
