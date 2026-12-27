# two synthetic cameras from one real talk, each frame stamped with its shared-clock frame number
import subprocess as sp,sys
B="ffmpeg -v error -y ".split()
sp.check_call(B+["-i","../ps/ps.mp4","-t","28","-vf","fps=25,scale=1920:1080,format=yuv420p","-c:v","libx264","-preset","veryfast","-crf","16","-g","12","-ar","48000","-ac","2","-c:a","pcm_s16le","t28.mkv"])
# 28 s talk, 5 s still and silent, 28 s talk
sp.check_call(B+["-i","t28.mkv","-filter_complex","[0:v]split[a][b];[a]tpad=stop_mode=clone:stop_duration=5,trim=end_frame=825[x];[x][b]concat=n=2:v=1[v];[0:a]asplit[c][d];[c]apad=pad_dur=5,atrim=end=33[y];[y][d]concat=n=2:v=0:a=1[s];anoisesrc=a=0.002:d=61:r=48000,aformat=channel_layouts=stereo[n];[s][n]amix=2:normalize=0[o]","-map","[v]","-map","[o]","-c:v","libx264","-preset","veryfast","-crf","16","-g","12","-c:a","pcm_s16le","base.mkv"])
stamp=lambda off:",".join([f"drawbox=x={20+i*44}:y=20:w=40:h=40:t=fill:color=white:enable='mod(floor((n+{off})/{2**i}),2)'" for i in range(11)])
bg="drawbox=x=0:y=0:w=520:h=80:t=fill:color=black,"
A=f"boxblur=22:enable='between(t,44,47)+between(t,57,58.5)',{bg}{stamp(0)}"
# B starts 3.2 s (80 frames) later on the shared clock
t=lambda a,b:f"between(t,{a}-3.2,{b}-3.2)"
Bv=(f"crop=1200:675:'360+(1-lt(t,{40-3.2}))*lt(t,{42-3.2})*300*sin(t*23)':'60+(1-lt(t,{40-3.2}))*lt(t,{42-3.2})*50*sin(t*31)',scale=1920:1080,format=gbrp,lutrgb=r='255*pow(pow(val/255,2.2)*0.85,1/2.2)':g='255*pow(pow(val/255,2.2)*0.70,1/2.2)':b='255*pow(pow(val/255,2.2)*0.42,1/2.2)',format=yuv420p,"
    f"boxblur=22:enable='{t(12,15)}+{t(57,58.5)}',drawbox=t=fill:color=black:enable='{t(24,27)}',{bg}{stamp(80)}")
sp.check_call(B+["-i","base.mkv","-vf",A,"-c:v","libx264","-preset","veryfast","-crf","18","-g","12","-c:a","aac","-b:a","192k","camA/A001.MP4"])
sp.check_call(B+["-ss","3.2","-i","base.mkv","-t","50","-vf",Bv,"-c:v","libx264","-preset","veryfast","-crf","18","-g","12","-af","highpass=200,lowpass=5000,volume=0.35,aecho=0.8:0.6:40:0.3","-c:a","aac","-b:a","192k","camB/B001.MP4"])
