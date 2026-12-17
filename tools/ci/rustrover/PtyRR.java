import com.pty4j.PtyProcess;
import com.pty4j.PtyProcessBuilder;
import java.io.EOFException;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.concurrent.TimeUnit;
import java.util.regex.Pattern;

/** Banc en invité vierge, sans identifiant. Ne jamais valider de choix de connexion. */
public class PtyRR {
    private static final Pattern CSI = Pattern.compile("\\x1b\\[[0-9;?$>]*[a-zA-Z]");
    private static final String REPO = "https://github.com/bcharthur/bouchaud-os.git";
    private final PtyProcess p;

    PtyRR() throws IOException {
        // Aucun profil réel ni secret dans le processus du test.
        Files.createDirectory(Path.of("/home/atelier"));
        var env = new HashMap<String, String>();
        env.put("PATH", "/bin:/usr/bin");
        env.put("SHELL", "/bin/sh");
        env.put("LANG", "C.UTF-8");
        env.put("TMPDIR", "/tmp");
        env.put("TERM", "xterm-256color");
        env.put("HOME", "/home/atelier");
        env.put("GIT_TERMINAL_PROMPT", "0");
        env.put("GIT_SSL_CAINFO", "/etc/ssl/certs/ca-certificates.crt");
        p = new PtyProcessBuilder(new String[]{"/bin/sh", "-i"})
            .setEnvironment(env).setDirectory("/home/atelier")
            .setInitialColumns(126).setInitialRows(38).start();
    }

    private void envoie(String s) throws IOException {
        p.getOutputStream().write(s.getBytes(StandardCharsets.UTF_8));
        p.getOutputStream().flush();
    }

    private void attend(String motif) throws IOException {
        var re = Pattern.compile(motif);
        byte[] buf = new byte[4096];
        String texte = "";
        while (true) {
            int n = p.getInputStream().read(buf);
            if (n < 0) throw new EOFException(motif);
            texte += new String(buf, 0, n, StandardCharsets.UTF_8);
            if (texte.contains("\033[6n")) {
                envoie("\033[1;1R");
                texte = texte.replace("\033[6n", "");
            }
            if (texte.contains("\033]11;?")) {
                envoie("\033]11;rgb:0000/0000/0000\007");
                texte = texte.replace("\033]11;?", "");
            }
            if (re.matcher(CSI.matcher(texte).replaceAll("")).find()) return;
            if (texte.length() > 8192) texte = texte.substring(texte.length() - 4096);
        }
    }

    private void parcours(String sha) throws Exception {
        envoie("echo test$((2+3))\r");
        attend("test5");
        System.out.println("PTYJ_SHELL_OK");
        envoie("git clone --quiet --single-branch --depth=1 --no-tags " + REPO +
               " projet && cd projet && test -f Cargo.toml && git rev-parse HEAD\r");
        attend(sha);
        System.out.println("PTYJ_CLONE_OK " + sha);
        envoie("exec /usr/bin/codex\r");
        attend(">\\s*1[.] Sign in with ChatGPT");
        System.out.println("PTYJ_CODEX_ACCUEIL");
        Thread.sleep(800); // Attendre la fin du premier rendu de la liste.
        envoie("\033[B");
        attend(">\\s*2[.] Sign in with Device Code");
        System.out.println("PTYJ_CODEX_BAS");
        Thread.sleep(250);
        envoie("\033[A");
        attend(">\\s*1[.] Sign in with ChatGPT");
        System.out.println("PTYJ_CODEX_HAUT");
        Thread.sleep(250);
        envoie("\003");
        if (!p.waitFor(4, TimeUnit.SECONDS)) throw new IOException("sortie de Codex");
        if (p.exitValue() != 0) throw new IOException("code de sortie " + p.exitValue());
        System.out.println("PTYJ_FIN 0");
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 1 || !args[0].matches("[a-f0-9]{40}")) throw new IllegalArgumentException();
        var limite = new java.util.Timer(true);
        limite.schedule(new java.util.TimerTask() {
            public void run() { System.err.println("PTYJ_DELAI"); System.exit(2); }
        }, 180_000);
        var test = new PtyRR();
        try { test.parcours(args[0]); }
        finally { if (test.p.isAlive()) test.p.destroyForcibly(); }
    }
}
