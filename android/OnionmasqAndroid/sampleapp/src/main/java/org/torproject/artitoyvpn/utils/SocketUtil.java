package org.torproject.artitoyvpn.utils;

import android.content.Context;
import android.os.ParcelFileDescriptor;
import android.util.Log;

import org.torproject.artitoyvpn.vpn.VpnServiceCommand;
import org.torproject.onionmasq.logging.LogObservable;
import org.torproject.onionmasq.utils.OnionmasqHelper;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.PrintWriter;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.net.SocketAddress;

public class SocketUtil {

    public static void startVPNAndTestProtect(Context context) {
        new Thread(() -> {
            Socket socket = null;
            try {
                // 1. create a socket
                // InetSocketAddress to specify a timeout for client
                // socket
                SocketAddress sockaddr = new InetSocketAddress(
                        "www.yahoo.com", 80);
                // creates the new Socket
                socket = new Socket();
                socket.connect(sockaddr, 10000);
                int fd = ParcelFileDescriptor.fromSocket(socket).getFd();
                socket.isConnected();

                // 2. start vpn
                VpnServiceCommand.startVpn(context);
                Thread.sleep(3000);

                // 3. protect fd
                OnionmasqHelper.protect(fd);

                // 4. check if  we get a reply

                BufferedReader in = new BufferedReader(
                        new InputStreamReader(socket.getInputStream()));
                PrintWriter socketOut = new PrintWriter(
                        socket.getOutputStream());
                StringBuffer req = new StringBuffer();
                req.append("GET / HTTP/1.1\n");
                req.append("Host: www.yahoo.com\n");
                req.append("Accept-Language: en-US,en;q=0.5\n");
                req.append("\n\n");
                socketOut.print(req);
                socketOut.flush();
                String line;

                // read the response
                boolean loop = true;
                StringBuilder sb = new StringBuilder(8096);
                while (loop) {
                    if (in.ready()) {
                        int i = 0;
                        while (i != -1) {
                            i = in.read();
                            sb.append((char) i);
                        }
                        loop = false;
                    }
                }

                Log.d("TESTPROTECT", sb.toString());
                LogObservable.getInstance().addLog(sb.toString());

                in.close();
                socketOut.close();
                socket.close();



   /*             boolean autoflush = true;
                PrintWriter out = new PrintWriter(socket.getOutputStream(), autoflush);

                StringBuffer req = new StringBuffer();
                req.append("GET / HTTP/1.1\n");
                req.append("Host: www.yahoo.com\n");
                req.append("Accept-Language: en-US,en;q=0.5\n");
                req.append("\n\n");
                socketOut.print(req);
                socketOut.flush();


                BufferedReader in = new BufferedReader(new InputStreamReader(socket.getInputStream()));
                // send an HTTP request to the web server
                out.println("GET / HTTP/1.1");
                out.println("Host: www.wtfismyip.com");
                out.println("Connection: Close");
                out.println();

                // read the response
                boolean loop = true;
                StringBuilder sb = new StringBuilder(8096);
                while (loop) {
                    if (in.ready()) {
                        int i = 0;
                        while (i != -1) {
                            i = in.read();
                            sb.append((char) i);
                        }
                        loop = false;
                    }
                }

                Log.d("TESTPROTECT", sb.toString());
                LogObservable.getInstance().addLog(sb.toString());
                socket.close();
                */
            } catch (IOException | InterruptedException e) {
                e.printStackTrace();
            }

        }).start();
    }

}
