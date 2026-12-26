// What the drawing remembers. All of it is an example; nothing here touches a computer.
const Q=new URLSearchParams(location.search);
const st={page:'network',lang:'ar',theme:'light',wall:'silk',glass:'2',bare:'',find:'',y:'0',tab:'',open:'',app:'',step:''};
for(const k in st)if(Q.has(k))st[k]=Q.get(k);
const V={unlocked:1,
 wifi:1,net:'home',ipmode:'auto',fw:1,ping:1,ports:[7,80],
 daylight:1,clear:50,size:'100',accent:0,fit:'fill',icons:1,widgets:1,meters:1,
 bright:80,res:'1366',vol:55,mute:0,out:'auto',
 dnd:0,plan:1,from:'22:00',to:'07:00',onlock:0,nSystem:1,nBrowser:1,nAi:1,nCube:0,
 font:'100',contrast:0,calm:0,
 kLang:'ar',kAr:1,kEn:1,kFr:1,delay:45,rate:70,
 mspeed:50,natural:'on',tspeed:60,tap:1,two:1,
 screen:'5',lock:'10',lid:'lock',askpw:1,
 zone:'algiers',ntp:1,h24:'24',secs:0,
 dWeb:'browser',dPic:'images',dTxt:'editor',dPdf:'browser',dMus:'none',
 pBrowserNet:'yes',pBrowserMic:'ask',pBrowserCam:'no',pCubeNet:'no',pCalcNet:'no',
 emptied:0,ai:1,host:'sefar-samsung',copied:0};
