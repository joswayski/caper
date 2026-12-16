import Wordmark from "../components/Wordmark";
import SquishyCaper from "../components/SquishyCaper";
import "../pages/call.css";
import "../chat/chat.css";
import "./spaces.css";

/** Also rendered on the server while the client-only route boots. */
export default function SpacesLoading() {
  return (
    <main className="call-page spaces-loading-page" aria-busy="true">
      <section className="spaces-room spaces-loading">
        <div className="spaces-loading-center">
          <Wordmark />
          <SquishyCaper
            size={156}
            reportClient="web"
            status={
              <p className="spaces-loading-status" role="status">
                Loading your spaces…
              </p>
            }
          />
        </div>
      </section>
    </main>
  );
}
