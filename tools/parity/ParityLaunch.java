import java.awt.BorderLayout;
import java.awt.Canvas;
import java.awt.Component;
import java.awt.Dimension;
import java.awt.Frame;
import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Field;
import net.minecraft.client.Minecraft;
import org.lwjgl.input.Mouse;

/**
 * Starts the original Beta 1.7.3 client as Minecraft.startMainThread does
 * (Minecraft.java:1482-1510), opens the worlds named on the command line one
 * after the other, and takes the game's own screenshot of each
 * (ScreenShotHelper.java) after a number of ticks. No key or mouse is needed.
 *
 * It lives in the unnamed package, beside the obfuscated classes of the jar:
 * kq MinecraftImpl, yo SoundManager, vy MouseHelper, gr Session, os
 * PlayerControllerSP, hj ScreenShotHelper, ls EntityLiving, da GuiScreen, fd
 * World, fu GuiMainMenu, kj GameWindowListener, px EntityRenderer. Of Minecraft,
 * B is sndManager, C mouseHelper, V ticksRan, c playerController, k session, l
 * minecraftUri, t entityRenderer, h thePlayer, d and e the display's size.
 * run.sh compiles and starts it.
 *
 * Usage: ParityLaunch OUT_DIR WORLD:TICKS...
 */
public final class ParityLaunch {
    static Minecraft mc;
    static PrintStream log = System.out;

    /** SoundManager.func_338_a is called once a frame, on the game's thread,
     *  after the ticks and before the last frame is shown: the driver's turn. */
    static final class Sound extends yo {
        private final Driver driver;

        Sound(Driver driver) {
            this.driver = driver;
        }

        @Override
        public void a(ls player, float partialTicks) {
            super.a(player, partialTicks);
            driver.frame(player);
        }

        @Override
        public void b(String name, float x, float y, float z, float volume, float pitch) {
            log.println("sound: " + name + " vol " + volume + " pitch " + pitch);
            super.b(name, x, y, z, volume, pitch);
        }
    }

    /** The real pointer must not turn the camera. */
    static final class NoMouse extends vy {
        NoMouse(Component c) {
            super(c);
        }

        @Override
        public void c() {
            Mouse.getDX();
            Mouse.getDY();
            this.a = 0;
            this.b = 0;
        }
    }

    static final class Driver {
        private final File out;
        private final String[] views;
        private int next = 0;
        private long until;
        private boolean open;

        Driver(File out, String[] views) {
            this.out = out;
            this.views = views;
        }

        void frame(ls player) {
            try {
                if (!open) {
                    // The first frames show the title screen.
                    if (next == 0 && until++ < 20) {
                        return;
                    }
                    if (next == views.length) {
                        mc.f();
                        return;
                    }
                    String[] view = views[next].split(":");
                    log.println("open " + view[0]);
                    // GuiSelectWorld.selectWorld
                    mc.a((da) null);
                    mc.c = new os(mc);
                    mc.a(view[0], view[0], 0L);
                    mc.a((da) null);
                    until = ticks() + Integer.parseInt(view[1]);
                    open = true;
                } else if (ticks() >= until) {
                    String name = views[next].split(":")[0];
                    String said = hj.a(out, mc.d, mc.e);
                    // It names the file by the time: name it by the view.
                    File file = new File(new File(out, "screenshots"), said.substring(said.lastIndexOf(' ') + 1));
                    if (!file.renameTo(new File(out, name + ".png"))) {
                        throw new IllegalStateException(said);
                    }
                    log.println("done " + name + " at " + mc.h.aM + " " + mc.h.aN + " " + mc.h.aO
                        + " look " + mc.h.aS + " " + mc.h.aT);
                    leave();
                    open = false;
                    next++;
                }
                // A window without the focus opens the pause menu after half a
                // second (EntityRenderer.java:330). Ours never has the focus,
                // and opening a world takes longer.
                prevFrameTime.setLong(mc.t, System.currentTimeMillis());
            } catch (Throwable e) {
                e.printStackTrace(log);
                log.println("FAILED");
                System.exit(1);
            }
        }

        /** GuiIngameMenu's "Save and quit to title". */
        private void leave() throws Exception {
            mc.a((fd) null);
            mc.a(new fu());
        }

        private long ticks() throws Exception {
            return ticksRan.getInt(mc);
        }
    }

    static Field ticksRan;
    static Field prevFrameTime;

    public static void main(String[] args) throws Exception {
        File out = new File(args[0]).getAbsoluteFile();
        String[] views = new String[args.length - 1];
        System.arraycopy(args, 1, views, 0, views.length);
        ticksRan = Minecraft.class.getDeclaredField("V");
        ticksRan.setAccessible(true);
        prevFrameTime = px.class.getDeclaredField("H");
        prevFrameTime.setAccessible(true);

        Frame frame = new Frame("Minecraft");
        final Canvas canvas = new Canvas();
        frame.setLayout(new BorderLayout());
        frame.add(canvas, "Center");
        canvas.setPreferredSize(new Dimension(854, 480));
        frame.pack();
        mc = new kq(frame, canvas, null, 854, 480, false, frame);
        Thread game = new Thread(mc, "Minecraft main thread");
        mc.l = "www.minecraft.net";
        mc.k = new gr("parity", "-");
        // Before the game starts: startGame initialises it as its own.
        mc.B = new Sound(new Driver(out, views));
        frame.setVisible(true);
        frame.addWindowListener(new kj(mc, game));
        game.start();

        // startGame makes the MouseHelper, and needs a display for it.
        while (mc.C == null) {
            Thread.sleep(1);
        }
        mc.C = new NoMouse(canvas);
    }
}
